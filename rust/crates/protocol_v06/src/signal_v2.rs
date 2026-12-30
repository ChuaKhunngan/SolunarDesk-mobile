//! Clean-room MPL-2.0 viewer-only `Solunar Signal v2` (SSV2) & `BYOR Relay v2` client.
//!
//! Interoperates with SolunarDesk 1.0.x desktop hosts over:
//! - `wss://` (TLS 1.2/1.3 via pure-Rust `rustls` + `webpki-roots` on port 443)
//! - `ws://` (plaintext WebSocket)
//! - `tcp://` / `host:port` (length-prefixed TCP, default port 21126)
//!
//! Establishes zero-relay direct TCP sessions (IPv4 + IPv6 concurrent race) first,
//! falling back to `BYOR Relay v2` (`0x11` pairing) when the host supplies a `RelayTicket`.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use crypto_box::aead::Aead;
use crypto_box::{Nonce, PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use rand::RngCore;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{lookup_host, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::framing::ProtocolTcpStream;
use crate::kernel::TransportKind;
use crate::signal::{EstablishedTransport, SignalError};

pub const DEFAULT_SIGNAL_V2_URL: &str = "wss://solunardesk.chuakhunngan.uk";
pub const DEFAULT_SIGNAL_V2_TCP_PORT: u16 = 21126;

const SIGNAL_V2_MAGIC: [u8; 4] = *b"SSV2";
const SIGNAL_V2_VERSION: u8 = 1;
const SUITE_X25519: u8 = 0x01;
const SIG_ALG_ED25519: u8 = 0x01;

const MAX_ID_BYTES: usize = 64;
const MAX_KEM_BLOB_BYTES: usize = 16 * 1024;
const MAX_ENVELOPE_BYTES: usize = 24 * 1024;
const MAX_RELAY_ENDPOINT_BYTES: usize = 256;
const MAX_RELAY_TOKEN_BYTES: usize = 512;
const MAX_QUERY_IDS: usize = 64;

const FRAME_REGISTER: u8 = 0x01;
const FRAME_ENVELOPE: u8 = 0x02;
const FRAME_OFFLINE: u8 = 0x03;
const FRAME_PING: u8 = 0x04;
const FRAME_PONG: u8 = 0x05;
const FRAME_QUERY_ONLINE: u8 = 0x06;
const FRAME_ONLINE_RESULT: u8 = 0x07;

const RELAY_CLIENT_PAIR: u8 = 0x11;
const RELAY_OK: u8 = 0x00;

const REPLY_SIG_DOMAIN: &[u8] = b"SOLUNAR_SIG_V2_REPLY:";
const REPLY_KEM_BLOB_LEN: usize = 32 + 32 + 64;
const V2_REPLY_PLAIN_MAGIC: [u8; 4] = *b"SVR2";

const V2_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const V2_REPLY_TIMEOUT: Duration = Duration::from_secs(8);
const V2_DIRECT_TCP_TIMEOUT: Duration = Duration::from_millis(2400);
const V2_SLNP_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const DIRECT_TCP_HEADSTART_DELAY: Duration = Duration::from_millis(250);
const V2_QUERY_TIMEOUT: Duration = Duration::from_secs(4);

/// Returns true for Clash/Mihomo/Surge TUN Fake-IP space (`198.18.0.0/15`).
pub fn is_fake_tun_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 198 && (o[1] == 18 || o[1] == 19)
        }
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| is_fake_tun_ip(IpAddr::V4(v4))),
    }
}

/// Returns true if the configured endpoint string targets Signal v2 (`wss://`, `ws://`,
/// `tcp://`, or explicit `:21126`). Empty string also defaults to Signal v2 first.
pub fn is_signal_v2_endpoint(addr: &str) -> bool {
    let s = addr.trim();
    s.is_empty()
        || s.starts_with("wss://")
        || s.starts_with("ws://")
        || s.starts_with("tcp://")
        || s.ends_with(":21126")
}

pub fn effective_signal_v2_endpoint(addr: &str) -> String {
    let s = addr.trim();
    if s.is_empty() {
        DEFAULT_SIGNAL_V2_URL.to_string()
    } else if s.starts_with("wss://") || s.starts_with("ws://") {
        s.to_string()
    } else {
        let body = s.strip_prefix("tcp://").unwrap_or(s);
        if body.contains(':') {
            s.to_string()
        } else {
            format!("{s}:{DEFAULT_SIGNAL_V2_TCP_PORT}")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalEnvelope {
    pub to_id: String,
    pub from_id: String,
    pub msg_id: u64,
    pub ts_ms: u64,
    pub ttl_ms: u32,
    pub suite_id: u8,
    pub sig_alg: u8,
    pub kem_blob: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl SignalEnvelope {
    pub fn encode(&self) -> Result<Vec<u8>, &'static str> {
        if self.to_id.is_empty() || self.to_id.len() > MAX_ID_BYTES {
            return Err("invalid to_id length");
        }
        if self.from_id.is_empty() || self.from_id.len() > MAX_ID_BYTES {
            return Err("invalid from_id length");
        }
        if self.kem_blob.len() > MAX_KEM_BLOB_BYTES {
            return Err("kem_blob exceeds cap");
        }
        let est = 4 + 1 + 1 + 1
            + 2 + self.to_id.len()
            + 2 + self.from_id.len()
            + 8 + 8 + 4
            + 2 + self.kem_blob.len()
            + 4 + self.ciphertext.len();
        if est > MAX_ENVELOPE_BYTES {
            return Err("envelope exceeds cap");
        }
        let mut out = Vec::with_capacity(est);
        out.extend_from_slice(&SIGNAL_V2_MAGIC);
        out.push(SIGNAL_V2_VERSION);
        out.push(self.suite_id);
        out.push(self.sig_alg);
        put_u16_le(&mut out, self.to_id.as_bytes());
        put_u16_le(&mut out, self.from_id.as_bytes());
        out.extend_from_slice(&self.msg_id.to_le_bytes());
        out.extend_from_slice(&self.ts_ms.to_le_bytes());
        out.extend_from_slice(&self.ttl_ms.to_le_bytes());
        put_u16_le(&mut out, &self.kem_blob);
        out.extend_from_slice(&(self.ciphertext.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.ciphertext);
        Ok(out)
    }

    pub fn decode(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() > MAX_ENVELOPE_BYTES {
            return Err("envelope exceeds cap");
        }
        if raw.len() < 7 || raw[0..4] != SIGNAL_V2_MAGIC || raw[4] != SIGNAL_V2_VERSION {
            return Err("invalid signal v2 magic or version");
        }
        let suite_id = raw[5];
        let sig_alg = raw[6];
        let mut cur = 7;

        let to_bytes = take_u16_le(raw, &mut cur)?;
        if to_bytes.is_empty() || to_bytes.len() > MAX_ID_BYTES {
            return Err("invalid to_id");
        }
        let to_id = std::str::from_utf8(to_bytes)
            .map_err(|_| "to_id not utf-8")?
            .to_owned();

        let from_bytes = take_u16_le(raw, &mut cur)?;
        if from_bytes.is_empty() || from_bytes.len() > MAX_ID_BYTES {
            return Err("invalid from_id");
        }
        let from_id = std::str::from_utf8(from_bytes)
            .map_err(|_| "from_id not utf-8")?
            .to_owned();

        let msg_id = take_u64_le(raw, &mut cur)?;
        let ts_ms = take_u64_le(raw, &mut cur)?;
        let ttl_ms = take_u32_le(raw, &mut cur)?;
        let kem_blob = take_u16_le(raw, &mut cur)?;
        if kem_blob.len() > MAX_KEM_BLOB_BYTES {
            return Err("kem_blob exceeds cap");
        }
        let ct_len = take_u32_le(raw, &mut cur)? as usize;
        if cur + ct_len != raw.len() {
            return Err("invalid ciphertext length");
        }
        Ok(Self {
            to_id,
            from_id,
            msg_id,
            ts_ms,
            ttl_ms,
            suite_id,
            sig_alg,
            kem_blob: kem_blob.to_vec(),
            ciphertext: raw[cur..].to_vec(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayTicket {
    pub endpoint: String,
    pub expires_at_ms: u64,
    pub token: Vec<u8>,
}

impl RelayTicket {
    pub fn decode(raw: &[u8]) -> Result<Self, &'static str> {
        let mut cur = 0;
        let ep_bytes = take_u16_le(raw, &mut cur)?;
        if ep_bytes.is_empty() || ep_bytes.len() > MAX_RELAY_ENDPOINT_BYTES {
            return Err("invalid relay endpoint length");
        }
        let endpoint = std::str::from_utf8(ep_bytes)
            .map_err(|_| "relay endpoint not utf-8")?
            .to_owned();
        let expires_at_ms = take_u64_le(raw, &mut cur)?;
        let token = take_u16_le(raw, &mut cur)?;
        if token.len() > MAX_RELAY_TOKEN_BYTES || cur != raw.len() {
            return Err("invalid relay token length");
        }
        Ok(Self {
            endpoint,
            expires_at_ms,
            token: token.to_vec(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V2ReplyPayload {
    pub ticket: Option<RelayTicket>,
    pub direct_endpoints: Vec<String>,
}

impl V2ReplyPayload {
    pub fn decode(raw: &[u8]) -> Result<Self, &'static str> {
        if raw.len() >= 6 && raw[0..4] == V2_REPLY_PLAIN_MAGIC {
            let mut cur = 4;
            let ticket_bytes = take_u16_le(raw, &mut cur)?;
            let ticket = if ticket_bytes.is_empty() {
                None
            } else {
                Some(RelayTicket::decode(ticket_bytes)?)
            };
            let direct_bytes = take_u16_le(raw, &mut cur)?;
            if cur != raw.len() {
                return Err("trailing bytes in SVR2 payload");
            }
            let direct_endpoints = if direct_bytes.is_empty() {
                Vec::new()
            } else {
                std::str::from_utf8(direct_bytes)
                    .map_err(|_| "direct_endpoints not utf-8")?
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            };
            return Ok(Self {
                ticket,
                direct_endpoints,
            });
        }
        let ticket = RelayTicket::decode(raw)?;
        Ok(Self {
            ticket: Some(ticket),
            direct_endpoints: Vec::new(),
        })
    }
}

fn put_u16_le(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(data);
}

fn take_u16_le<'a>(raw: &'a [u8], cur: &mut usize) -> Result<&'a [u8], &'static str> {
    if *cur + 2 > raw.len() {
        return Err("truncated u16");
    }
    let len = u16::from_le_bytes([raw[*cur], raw[*cur + 1]]) as usize;
    *cur += 2;
    if *cur + len > raw.len() {
        return Err("truncated slice");
    }
    let s = &raw[*cur..*cur + len];
    *cur += len;
    Ok(s)
}

fn take_u32_le(raw: &[u8], cur: &mut usize) -> Result<u32, &'static str> {
    if *cur + 4 > raw.len() {
        return Err("truncated u32");
    }
    let v = u32::from_le_bytes([raw[*cur], raw[*cur + 1], raw[*cur + 2], raw[*cur + 3]]);
    *cur += 4;
    Ok(v)
}

fn take_u64_le(raw: &[u8], cur: &mut usize) -> Result<u64, &'static str> {
    if *cur + 8 > raw.len() {
        return Err("truncated u64");
    }
    let mut b = [0u8; 8];
    b.copy_from_slice(&raw[*cur..*cur + 8]);
    *cur += 8;
    Ok(u64::from_le_bytes(b))
}

fn build_reply_sig_payload(
    from_id: &str,
    host_id: &str,
    msg_id: u64,
    ctrl_ephem_pk: &[u8; 32],
    host_ephem_pk: &[u8; 32],
    ciphertext: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        REPLY_SIG_DOMAIN.len()
            + 2 + from_id.len()
            + 2 + host_id.len()
            + 8 + 32 + 32
            + 4 + ciphertext.len(),
    );
    out.extend_from_slice(REPLY_SIG_DOMAIN);
    put_u16_le(&mut out, from_id.as_bytes());
    put_u16_le(&mut out, host_id.as_bytes());
    out.extend_from_slice(&msg_id.to_le_bytes());
    out.extend_from_slice(ctrl_ephem_pk);
    out.extend_from_slice(host_ephem_pk);
    out.extend_from_slice(&(ciphertext.len() as u32).to_le_bytes());
    out.extend_from_slice(ciphertext);
    out
}

/// Verifies the host's Ed25519 signature over the Signal v2 reply transcript and
/// decrypts the `SVR2` reply payload with the viewer's ephemeral X25519 secret key.
pub fn open_x25519_host_reply(
    req_from_id: &str,
    expected_host_id: &str,
    req_msg_id: u64,
    ctrl_ephem_pk: &[u8; 32],
    ctrl_ephem_sk: &BoxSecretKey,
    reply: &SignalEnvelope,
) -> Result<(V2ReplyPayload, [u8; 32]), SignalError> {
    if reply.from_id != expected_host_id || reply.to_id != req_from_id {
        return Err(SignalError::PeerRejected(format!(
            "signal v2 reply routing mismatch (from={}, to={})",
            reply.from_id, reply.to_id
        )));
    }
    if reply.suite_id != SUITE_X25519 || reply.kem_blob.len() != REPLY_KEM_BLOB_LEN {
        return Err(SignalError::PeerRejected(format!(
            "signal v2 invalid X25519 reply kem_blob (suite={}, len={})",
            reply.suite_id,
            reply.kem_blob.len()
        )));
    }
    let mut host_ephem_pk = [0u8; 32];
    host_ephem_pk.copy_from_slice(&reply.kem_blob[0..32]);
    let mut host_sign_pk = [0u8; 32];
    host_sign_pk.copy_from_slice(&reply.kem_blob[32..64]);
    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&reply.kem_blob[64..128]);

    let vk = VerifyingKey::from_bytes(&host_sign_pk)
        .map_err(|_| SignalError::PeerRejected("invalid host Ed25519 key".to_string()))?;
    let sig = Signature::from_bytes(&sig_bytes);
    let transcript = build_reply_sig_payload(
        req_from_id,
        expected_host_id,
        req_msg_id,
        ctrl_ephem_pk,
        &host_ephem_pk,
        &reply.ciphertext,
    );
    vk.verify(&transcript, &sig)
        .map_err(|_| SignalError::PeerRejected("host Signal v2 signature invalid".to_string()))?;

    if reply.ciphertext.len() <= 24 {
        return Err(SignalError::PeerRejected(
            "signal v2 ciphertext too short".to_string(),
        ));
    }
    let nonce = Nonce::from_slice(&reply.ciphertext[..24]);
    let salsa_box = SalsaBox::new(&BoxPublicKey::from(host_ephem_pk), ctrl_ephem_sk);
    let plain = salsa_box
        .decrypt(nonce, &reply.ciphertext[24..])
        .map_err(|_| SignalError::PeerRejected("signal v2 decrypt failed".to_string()))?;
    let decoded = V2ReplyPayload::decode(&plain)
        .map_err(|e| SignalError::PeerRejected(format!("signal v2 payload decode: {e}")))?;
    Ok((decoded, host_sign_pk))
}

fn tls_client_config() -> Arc<ClientConfig> {
    static CFG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        #[allow(deprecated)] // ring avoids C-compiler NDK deps; PQ ML-KEM-768 runs at SLNP layer
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        Arc::new(
            ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring TLS protocol versions")
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    })
    .clone()
}

struct ParsedWsUrl {
    is_tls: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_ws_url(url: &str) -> Option<ParsedWsUrl> {
    let (is_tls, rest, default_port) = if let Some(r) = url.strip_prefix("wss://") {
        (true, r, 443u16)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r, 80u16)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    let authority = authority.trim();
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(after_b) = authority.strip_prefix('[') {
        let (h, tail) = after_b.split_once(']')?;
        let p = if let Some(ps) = tail.strip_prefix(':') {
            ps.parse::<u16>().ok()?
        } else {
            default_port
        };
        (h.to_string(), p)
    } else if let Some((h, ps)) = authority.rsplit_once(':') {
        if let Ok(p) = ps.parse::<u16>() {
            (h.to_string(), p)
        } else {
            (authority.to_string(), default_port)
        }
    } else {
        (authority.to_string(), default_port)
    };
    Some(ParsedWsUrl {
        is_tls,
        host,
        port,
        path,
    })
}

/// Minimal RFC 6455 client transport over TLS (`wss://`) or TCP (`ws://`).
struct MiniWs<S> {
    io: S,
    read_buf: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> MiniWs<S> {
    async fn handshake(mut io: S, host: &str, port: u16, path: &str) -> Result<Self, SignalError> {
        let mut nonce = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let ws_key = base64::engine::general_purpose::STANDARD.encode(nonce);
        let host_header = if port == 443 || port == 80 {
            host.to_string()
        } else {
            format!("{host}:{port}")
        };
        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        io.write_all(req.as_bytes()).await?;
        io.flush().await?;

        let mut hdr_buf = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        loop {
            let n = io.read(&mut byte).await?;
            if n == 0 {
                return Err(SignalError::Connect {
                    addr: host_header,
                    detail: "WSS server closed during HTTP upgrade".to_string(),
                });
            }
            hdr_buf.push(byte[0]);
            if hdr_buf.len() >= 4 && &hdr_buf[hdr_buf.len() - 4..] == b"\r\n\r\n" {
                break;
            }
            if hdr_buf.len() > 8192 {
                return Err(SignalError::Connect {
                    addr: host_header,
                    detail: "WSS upgrade response header too large".to_string(),
                });
            }
        }
        let header_str = String::from_utf8_lossy(&hdr_buf);
        let first_line = header_str.lines().next().unwrap_or("");
        if !first_line.contains(" 101 ") {
            return Err(SignalError::Connect {
                addr: host_header,
                detail: format!("WSS upgrade rejected: {first_line}"),
            });
        }
        Ok(Self {
            io,
            read_buf: Vec::new(),
        })
    }

    async fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), SignalError> {
        let mut mask = [0u8; 4];
        rand::rngs::OsRng.fill_bytes(&mut mask);

        let mut frame = Vec::with_capacity(14 + payload.len());
        frame.push(0x80 | (opcode & 0x0F));
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else if len <= 65535 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.io.write_all(&frame).await?;
        self.io.flush().await?;
        Ok(())
    }

    async fn recv_message(&mut self) -> Result<Vec<u8>, SignalError> {
        self.read_buf.clear();
        loop {
            let mut hdr = [0u8; 2];
            self.io.read_exact(&mut hdr).await?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0F;
            let masked = (hdr[1] & 0x80) != 0;
            let len_code = hdr[1] & 0x7F;
            let payload_len: usize = match len_code {
                0..=125 => len_code as usize,
                126 => {
                    let mut ext = [0u8; 2];
                    self.io.read_exact(&mut ext).await?;
                    u16::from_be_bytes(ext) as usize
                }
                _ => {
                    let mut ext = [0u8; 8];
                    self.io.read_exact(&mut ext).await?;
                    u64::from_be_bytes(ext) as usize
                }
            };
            if payload_len > MAX_ENVELOPE_BYTES + 1024 {
                return Err(SignalError::PeerRejected(
                    "WSS frame exceeds size cap".to_string(),
                ));
            }
            let mask = if masked {
                let mut m = [0u8; 4];
                self.io.read_exact(&mut m).await?;
                Some(m)
            } else {
                None
            };
            let mut data = vec![0u8; payload_len];
            if payload_len > 0 {
                self.io.read_exact(&mut data).await?;
            }
            if let Some(m) = mask {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= m[i & 3];
                }
            }
            match opcode {
                0x9 => {
                    let _ = self.send_frame(0xA, &data).await;
                    continue;
                }
                0xA => continue,
                0x8 => {
                    return Err(SignalError::Io(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "WSS peer closed",
                    )));
                }
                0x0 | 0x1 | 0x2 => {
                    self.read_buf.extend_from_slice(&data);
                    if fin {
                        return Ok(std::mem::take(&mut self.read_buf));
                    }
                }
                _ => continue,
            }
        }
    }
}

enum V2Conn {
    Tcp(TcpStream),
    Ws(MiniWs<TcpStream>),
    Wss(MiniWs<TlsStream<TcpStream>>),
}

impl V2Conn {
    async fn connect(endpoint: &str) -> Result<Self, SignalError> {
        if let Some(ws_url) = parse_ws_url(endpoint) {
            let addr_str = format!("{}:{}", ws_url.host, ws_url.port);
            let tcp = timeout(V2_CONNECT_TIMEOUT, TcpStream::connect(&addr_str))
                .await
                .map_err(|_| SignalError::Connect {
                    addr: endpoint.to_string(),
                    detail: "WSS TCP connect timeout".to_string(),
                })?
                .map_err(|e| SignalError::Connect {
                    addr: endpoint.to_string(),
                    detail: e.to_string(),
                })?;
            let _ = tcp.set_nodelay(true);
            if ws_url.is_tls {
                let server_name = ServerName::try_from(ws_url.host.clone()).map_err(|_| {
                    SignalError::Connect {
                        addr: endpoint.to_string(),
                        detail: "invalid TLS SNI hostname".to_string(),
                    }
                })?;
                let connector = TlsConnector::from(tls_client_config());
                let tls = timeout(V2_CONNECT_TIMEOUT, connector.connect(server_name, tcp))
                    .await
                    .map_err(|_| SignalError::Connect {
                        addr: endpoint.to_string(),
                        detail: "WSS TLS handshake timeout".to_string(),
                    })?
                    .map_err(|e| SignalError::Connect {
                        addr: endpoint.to_string(),
                        detail: format!("TLS handshake failed: {e}"),
                    })?;
                let ws = timeout(
                    V2_CONNECT_TIMEOUT,
                    MiniWs::handshake(tls, &ws_url.host, ws_url.port, &ws_url.path),
                )
                .await
                .map_err(|_| SignalError::Connect {
                    addr: endpoint.to_string(),
                    detail: "WSS HTTP upgrade timeout".to_string(),
                })??;
                return Ok(Self::Wss(ws));
            }
            let ws = timeout(
                V2_CONNECT_TIMEOUT,
                MiniWs::handshake(tcp, &ws_url.host, ws_url.port, &ws_url.path),
            )
            .await
            .map_err(|_| SignalError::Connect {
                addr: endpoint.to_string(),
                detail: "WS HTTP upgrade timeout".to_string(),
            })??;
            return Ok(Self::Ws(ws));
        }

        let target = endpoint.strip_prefix("tcp://").unwrap_or(endpoint);
        let tcp = timeout(V2_CONNECT_TIMEOUT, TcpStream::connect(target))
            .await
            .map_err(|_| SignalError::Connect {
                addr: target.to_string(),
                detail: "signal v2 TCP connect timeout".to_string(),
            })?
            .map_err(|e| SignalError::Connect {
                addr: target.to_string(),
                detail: e.to_string(),
            })?;
        let _ = tcp.set_nodelay(true);
        Ok(Self::Tcp(tcp))
    }

    async fn send_binary(&mut self, frame: &[u8]) -> Result<(), SignalError> {
        match self {
            Self::Tcp(s) => {
                s.write_all(frame).await?;
                Ok(())
            }
            Self::Ws(ws) => ws.send_frame(0x2, frame).await,
            Self::Wss(ws) => ws.send_frame(0x2, frame).await,
        }
    }

    async fn write_register(&mut self, id: &str) -> Result<(), SignalError> {
        let mut frame = Vec::with_capacity(3 + id.len());
        frame.push(FRAME_REGISTER);
        frame.extend_from_slice(&(id.len() as u16).to_be_bytes());
        frame.extend_from_slice(id.as_bytes());
        self.send_binary(&frame).await
    }

    async fn write_envelope(&mut self, env: &SignalEnvelope) -> Result<(), SignalError> {
        let raw = env
            .encode()
            .map_err(|e| SignalError::PeerRejected(format!("signal v2 encode: {e}")))?;
        let mut frame = Vec::with_capacity(5 + raw.len());
        frame.push(FRAME_ENVELOPE);
        frame.extend_from_slice(&(raw.len() as u32).to_be_bytes());
        frame.extend_from_slice(&raw);
        self.send_binary(&frame).await
    }

    async fn write_query_online(&mut self, ids: &[String]) -> Result<(), SignalError> {
        let frame = encode_query_online_frame(ids);
        self.send_binary(&frame).await
    }

    async fn read_envelope_or_offline(&mut self) -> Result<Option<SignalEnvelope>, SignalError> {
        loop {
            match self {
                Self::Tcp(s) => {
                    let tag = s.read_u8().await?;
                    match tag {
                        FRAME_PONG | FRAME_PING => continue,
                        FRAME_ONLINE_RESULT => {
                            let count = s.read_u16().await? as usize;
                            if count > MAX_QUERY_IDS {
                                return Err(SignalError::PeerRejected(
                                    "invalid online result count".to_string(),
                                ));
                            }
                            for _ in 0..count {
                                let len = s.read_u16().await? as usize;
                                if len > MAX_ID_BYTES {
                                    return Err(SignalError::PeerRejected(
                                        "invalid online id length".to_string(),
                                    ));
                                }
                                let mut skip = vec![0u8; len];
                                s.read_exact(&mut skip).await?;
                            }
                            continue;
                        }
                        FRAME_ENVELOPE => {
                            let len = s.read_u32().await? as usize;
                            if len == 0 || len > MAX_ENVELOPE_BYTES {
                                return Err(SignalError::PeerRejected(format!(
                                    "invalid envelope length {len}"
                                )));
                            }
                            let mut buf = vec![0u8; len];
                            s.read_exact(&mut buf).await?;
                            let env = SignalEnvelope::decode(&buf).map_err(|e| {
                                SignalError::PeerRejected(format!("signal v2 decode: {e}"))
                            })?;
                            return Ok(Some(env));
                        }
                        FRAME_OFFLINE => {
                            let len = s.read_u16().await? as usize;
                            if len <= MAX_ID_BYTES {
                                let mut skip = vec![0u8; len];
                                s.read_exact(&mut skip).await?;
                            }
                            return Ok(None);
                        }
                        other => {
                            return Err(SignalError::PeerRejected(format!(
                                "unexpected signal v2 tag {other:#x}"
                            )))
                        }
                    }
                }
                Self::Ws(ws) => {
                    let data = ws.recv_message().await?;
                    if let Some(res) = parse_ws_envelope_frame(&data)? {
                        return Ok(res);
                    }
                }
                Self::Wss(ws) => {
                    let data = ws.recv_message().await?;
                    if let Some(res) = parse_ws_envelope_frame(&data)? {
                        return Ok(res);
                    }
                }
            }
        }
    }

    async fn read_online_result(&mut self) -> Result<Vec<String>, SignalError> {
        loop {
            match self {
                Self::Tcp(s) => {
                    let tag = s.read_u8().await?;
                    match tag {
                        FRAME_PONG | FRAME_PING => continue,
                        FRAME_ONLINE_RESULT => {
                            let count = s.read_u16().await? as usize;
                            if count > MAX_QUERY_IDS {
                                return Err(SignalError::PeerRejected(
                                    "invalid online result count".to_string(),
                                ));
                            }
                            let mut out = Vec::with_capacity(count);
                            for _ in 0..count {
                                let len = s.read_u16().await? as usize;
                                if len == 0 || len > MAX_ID_BYTES {
                                    return Err(SignalError::PeerRejected(
                                        "invalid online id length".to_string(),
                                    ));
                                }
                                let mut buf = vec![0u8; len];
                                s.read_exact(&mut buf).await?;
                                if let Ok(id) = String::from_utf8(buf) {
                                    out.push(id);
                                }
                            }
                            return Ok(out);
                        }
                        _ => continue,
                    }
                }
                Self::Ws(ws) => {
                    let data = ws.recv_message().await?;
                    if let Some(ids) = parse_ws_online_frame(&data)? {
                        return Ok(ids);
                    }
                }
                Self::Wss(ws) => {
                    let data = ws.recv_message().await?;
                    if let Some(ids) = parse_ws_online_frame(&data)? {
                        return Ok(ids);
                    }
                }
            }
        }
    }
}

fn parse_ws_envelope_frame(data: &[u8]) -> Result<Option<Option<SignalEnvelope>>, SignalError> {
    if data.is_empty() || data == b"pong" {
        return Ok(None);
    }
    match data[0] {
        FRAME_PONG | FRAME_PING | FRAME_ONLINE_RESULT => Ok(None),
        FRAME_OFFLINE => Ok(Some(None)),
        FRAME_ENVELOPE => {
            if data.len() < 5 {
                return Err(SignalError::PeerRejected(
                    "truncated WSS envelope header".to_string(),
                ));
            }
            let len = u32::from_be_bytes([data[1], data[2], data[3], data[4]]) as usize;
            if len == 0 || len > MAX_ENVELOPE_BYTES || 5 + len != data.len() {
                return Err(SignalError::PeerRejected(format!(
                    "invalid WSS envelope length {len}"
                )));
            }
            let env = SignalEnvelope::decode(&data[5..])
                .map_err(|e| SignalError::PeerRejected(format!("signal v2 decode: {e}")))?;
            Ok(Some(Some(env)))
        }
        other => Err(SignalError::PeerRejected(format!(
            "unexpected WSS signal v2 tag {other:#x}"
        ))),
    }
}

fn parse_ws_online_frame(data: &[u8]) -> Result<Option<Vec<String>>, SignalError> {
    if data.is_empty() || data == b"pong" || data[0] == FRAME_PONG {
        return Ok(None);
    }
    if data[0] != FRAME_ONLINE_RESULT {
        return Ok(None);
    }
    decode_online_result_frame(data).map(Some)
}

pub fn encode_query_online_frame(ids: &[String]) -> Vec<u8> {
    let valid: Vec<&str> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && s.len() <= MAX_ID_BYTES)
        .take(MAX_QUERY_IDS)
        .collect();
    let mut out = Vec::with_capacity(3 + valid.len() * 14);
    out.push(FRAME_QUERY_ONLINE);
    out.extend_from_slice(&(valid.len() as u16).to_be_bytes());
    for id in valid {
        out.extend_from_slice(&(id.len() as u16).to_be_bytes());
        out.extend_from_slice(id.as_bytes());
    }
    out
}

pub fn decode_online_result_frame(data: &[u8]) -> Result<Vec<String>, SignalError> {
    if data.len() < 3 || data[0] != FRAME_ONLINE_RESULT {
        return Err(SignalError::PeerRejected(
            "invalid online result frame".to_string(),
        ));
    }
    let count = u16::from_be_bytes([data[1], data[2]]) as usize;
    if count > MAX_QUERY_IDS {
        return Err(SignalError::PeerRejected(
            "online result count exceeds cap".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(count);
    let mut off = 3;
    for _ in 0..count {
        if off + 2 > data.len() {
            return Err(SignalError::PeerRejected(
                "truncated online result id length".to_string(),
            ));
        }
        let len = u16::from_be_bytes([data[off], data[off + 1]]) as usize;
        off += 2;
        if len == 0 || len > MAX_ID_BYTES || off + len > data.len() {
            return Err(SignalError::PeerRejected(
                "invalid online result id".to_string(),
            ));
        }
        let id = std::str::from_utf8(&data[off..off + len])
            .map_err(|_| SignalError::PeerRejected("online id not utf-8".to_string()))?
            .to_owned();
        off += len;
        out.push(id);
    }
    Ok(out)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_local_signal_endpoint(endpoint: &str) -> bool {
    let host = if let Some(ws) = parse_ws_url(endpoint) {
        ws.host
    } else {
        let stripped = endpoint.strip_prefix("tcp://").unwrap_or(endpoint).trim();
        if let Ok(sa) = stripped.parse::<SocketAddr>() {
            sa.ip().to_string()
        } else if let Some((h, _)) = stripped.rsplit_once(':') {
            h.trim_matches(|c| c == '[' || c == ']').to_string()
        } else {
            stripped.to_string()
        }
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_loopback() || crate::stun_punch::is_lan_ip(ip))
}

/// Filters `direct_endpoints` for usable `udp://` socket addresses (skipping Fake-IP `198.18.0.0/15`).
fn extract_udp_candidates(endpoints: &[String]) -> Vec<SocketAddr> {
    let mut out = Vec::new();
    for ep in endpoints {
        let Some(raw) = ep.strip_prefix("udp://") else {
            continue;
        };
        if let Ok(sa) = raw.trim().parse::<SocketAddr>() {
            let norm = crate::stun_punch::normalize_socket_addr(sa);
            if norm.port() == 0 || norm.ip().is_unspecified() || is_fake_tun_ip(norm.ip()) {
                continue;
            }
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
    }
    out
}

/// Filters `direct_endpoints` for usable `tcp://` targets (skipping Fake-IP `198.18.0.0/15`).
fn extract_tcp_candidates(endpoints: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for ep in endpoints {
        let Some(raw) = ep.strip_prefix("tcp://") else {
            continue;
        };
        let target = raw.trim();
        if target.is_empty() {
            continue;
        }
        if let Ok(sa) = target.parse::<SocketAddr>() {
            if sa.port() == 0 || sa.ip().is_unspecified() || is_fake_tun_ip(sa.ip()) {
                continue;
            }
        }
        if !out.iter().any(|s| s == target) {
            out.push(target.to_string());
        }
    }
    out
}

/// Concurrently races all host-advertised direct TCP candidates (IPv4 + IPv6).
async fn race_direct_tcp(candidates: &[String]) -> Option<ProtocolTcpStream> {
    if candidates.is_empty() {
        return None;
    }
    let mut set = JoinSet::new();
    for target in candidates {
        let addr = target.clone();
        set.spawn(async move {
            let resolved: Vec<SocketAddr> = timeout(V2_DIRECT_TCP_TIMEOUT, lookup_host(&addr))
                .await
                .ok()?
                .ok()?
                .filter(|sa| !is_fake_tun_ip(sa.ip()))
                .collect();
            for sa in resolved {
                if let Ok(Ok(stream)) = timeout(V2_DIRECT_TCP_TIMEOUT, TcpStream::connect(sa)).await
                {
                    let _ = stream.set_nodelay(true);
                    if let Ok(proto) = ProtocolTcpStream::from_tcp(stream) {
                        return Some(proto);
                    }
                }
            }
            None
        });
    }
    while let Some(res) = set.join_next().await {
        if let Ok(Some(stream)) = res {
            set.abort_all();
            return Some(stream);
        }
    }
    None
}

async fn try_udp_slnp_direct(
    prepared: crate::stun_punch::PreparedUdpPunch,
    udp_candidates: Vec<SocketAddr>,
    host_sign_pk: [u8; 32],
) -> Option<EstablishedTransport> {
    let win = crate::stun_punch::punch_udp_candidates(prepared, &udp_candidates).await?;
    let (stream, slnp_guard, slnp_input) = crate::slnp_transport::connect_slnp_over_udp(
        win.socket,
        win.peer,
        V2_SLNP_HANDSHAKE_TIMEOUT,
    )
    .await
    .ok()?;
    Some(EstablishedTransport {
        stream,
        transport: TransportKind::DirectUdpKcp,
        signed_id_pk: Vec::new(),
        peer_ed25519_pk: Some(host_sign_pk),
        kcp_guard: None,
        kcp_sibling: None,
        slnp_guard: Some(slnp_guard),
        slnp_input: Some(slnp_input),
    })
}

async fn connect_byor_relay_v2(
    peer_id: &str,
    ticket: &RelayTicket,
) -> Result<ProtocolTcpStream, SignalError> {
    let target = ticket
        .endpoint
        .strip_prefix("tcp://")
        .unwrap_or(&ticket.endpoint)
        .trim();
    let mut rel = timeout(V2_CONNECT_TIMEOUT, TcpStream::connect(target))
        .await
        .map_err(|_| SignalError::Connect {
            addr: target.to_string(),
            detail: "BYOR Relay v2 connect timeout".to_string(),
        })?
        .map_err(|e| SignalError::Connect {
            addr: target.to_string(),
            detail: e.to_string(),
        })?;
    let _ = rel.set_nodelay(true);

    rel.write_u8(RELAY_CLIENT_PAIR).await?;
    rel.write_u16(peer_id.len() as u16).await?;
    rel.write_all(peer_id.as_bytes()).await?;
    rel.write_u64(ticket.expires_at_ms).await?;
    rel.write_all(&ticket.token).await?;

    let status = timeout(V2_REPLY_TIMEOUT, rel.read_u8())
        .await
        .map_err(|_| SignalError::Timeout)??;
    if status != RELAY_OK {
        return Err(SignalError::RelayRefused(format!(
            "Solunar Relay v2 rejected pairing (status={status})"
        )));
    }
    Ok(ProtocolTcpStream::from_tcp(rel)?)
}

/// Viewer-only Signal v2 connection attempt:
/// 1) Pre-probes STUN & binds UDP sockets (IPv4 + optional global IPv6), attaching our
///    UDP candidates in the Signal v2 request envelope so SolunarDesk 1.0.0 punches back.
/// 2) Races UDP hole punch + KCP-over-UDP immediately against Direct TCP (250ms head-start for UDP).
/// 3) Falls back to BYOR Relay v2 if both direct paths fail and the host supplied a `RelayTicket`.
/// Returns `Ok(None)` if the peer is offline on Signal v2 (allowing clean fallback to legacy 0.6.5).
pub async fn try_establish_signal_v2(
    peer_id: &str,
    signal_server: &str,
    force_relay: bool,
) -> Result<Option<EstablishedTransport>, SignalError> {
    let endpoint = effective_signal_v2_endpoint(signal_server);
    let local_signal = is_local_signal_endpoint(&endpoint);

    let (conn_res, prepared_udp) = if force_relay {
        (V2Conn::connect(&endpoint).await, None)
    } else {
        tokio::join!(
            V2Conn::connect(&endpoint),
            crate::stun_punch::prepare_udp_punch(local_signal),
        )
    };
    let mut conn = conn_res?;

    let msg_id = now_ms();
    let mut rng = rand::rngs::OsRng;
    let rand_tag: u32 = rng.next_u32();
    let viewer_id = format!("sdm-v:{rand_tag:08x}");
    conn.write_register(&viewer_id).await?;

    let ctrl_sk = BoxSecretKey::generate(&mut rng);
    let ctrl_pk = *ctrl_sk.public_key().as_bytes();

    let controller_udp_csv = prepared_udp
        .as_ref()
        .map(|p| {
            p.all_candidates()
                .into_iter()
                .map(|a| a.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();

    let req = SignalEnvelope {
        to_id: peer_id.to_string(),
        from_id: viewer_id.clone(),
        msg_id,
        ts_ms: msg_id,
        ttl_ms: 5_000,
        suite_id: SUITE_X25519,
        sig_alg: SIG_ALG_ED25519,
        kem_blob: ctrl_pk.to_vec(),
        ciphertext: controller_udp_csv.into_bytes(),
    };
    conn.write_envelope(&req).await?;

    let reply_opt = timeout(V2_REPLY_TIMEOUT, conn.read_envelope_or_offline())
        .await
        .map_err(|_| SignalError::Timeout)??;
    let Some(reply) = reply_opt else {
        return Ok(None);
    };

    let (payload, host_sign_pk) =
        open_x25519_host_reply(&viewer_id, peer_id, msg_id, &ctrl_pk, &ctrl_sk, &reply)?;

    if !force_relay {
        let udp_candidates = extract_udp_candidates(&payload.direct_endpoints);
        let tcp_candidates = extract_tcp_candidates(&payload.direct_endpoints);

        let has_udp = prepared_udp.is_some() && !udp_candidates.is_empty();
        let has_tcp = !tcp_candidates.is_empty();

        match (prepared_udp, has_udp, has_tcp) {
            (Some(prep), true, true) => {
                let udp_fut = try_udp_slnp_direct(prep, udp_candidates, host_sign_pk);
                let tcp_fut = async move {
                    tokio::time::sleep(DIRECT_TCP_HEADSTART_DELAY).await;
                    race_direct_tcp(&tcp_candidates).await.map(|stream| {
                        EstablishedTransport {
                            stream,
                            transport: TransportKind::DirectTcp,
                            signed_id_pk: Vec::new(),
                            peer_ed25519_pk: Some(host_sign_pk),
                            kcp_guard: None,
                            kcp_sibling: None,
                            slnp_guard: None,
                            slnp_input: None,
                        }
                    })
                };
                tokio::pin!(udp_fut);
                tokio::pin!(tcp_fut);
                let mut udp_done = false;
                let mut tcp_done = false;
                while !udp_done || !tcp_done {
                    tokio::select! {
                        res = &mut udp_fut, if !udp_done => {
                            udp_done = true;
                            if let Some(est) = res {
                                return Ok(Some(est));
                            }
                        }
                        res = &mut tcp_fut, if !tcp_done => {
                            tcp_done = true;
                            if let Some(est) = res {
                                return Ok(Some(est));
                            }
                        }
                    }
                }
            }
            (Some(prep), true, false) => {
                if let Some(est) = try_udp_slnp_direct(prep, udp_candidates, host_sign_pk).await {
                    return Ok(Some(est));
                }
            }
            (_, false, true) => {
                if let Some(stream) = race_direct_tcp(&tcp_candidates).await {
                    return Ok(Some(EstablishedTransport {
                        stream,
                        transport: TransportKind::DirectTcp,
                        signed_id_pk: Vec::new(),
                        peer_ed25519_pk: Some(host_sign_pk),
                        kcp_guard: None,
                        kcp_sibling: None,
                        slnp_guard: None,
                        slnp_input: None,
                    }));
                }
            }
            _ => {}
        }
    }

    if let Some(ticket) = payload
        .ticket
        .filter(|t| !t.endpoint.trim().is_empty() && !t.token.is_empty())
    {
        let stream = connect_byor_relay_v2(peer_id, &ticket).await?;
        return Ok(Some(EstablishedTransport {
            stream,
            transport: TransportKind::Relay,
            signed_id_pk: Vec::new(),
            peer_ed25519_pk: Some(host_sign_pk),
            kcp_guard: None,
            kcp_sibling: None,
            slnp_guard: None,
            slnp_input: None,
        }));
    }

    Err(SignalError::Connect {
        addr: peer_id.to_string(),
        detail: "Direct UDP/KCP and TCP candidates unreachable and host has no BYOR Relay v2"
            .to_string(),
    })
}

/// One-shot real-time online peer query over Signal v2 (`0x06` -> `0x07`).
pub async fn query_online_peers(
    signal_server: &str,
    ids: &[String],
) -> Result<Vec<String>, SignalError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let endpoint = effective_signal_v2_endpoint(signal_server);
    let mut conn = timeout(V2_QUERY_TIMEOUT, V2Conn::connect(&endpoint))
        .await
        .map_err(|_| SignalError::Timeout)??;
    conn.write_query_online(ids).await?;
    timeout(V2_QUERY_TIMEOUT, conn.read_online_result())
        .await
        .map_err(|_| SignalError::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn signal_envelope_and_svr2_roundtrip() {
        let env = SignalEnvelope {
            to_id: "178777368".to_string(),
            from_id: "sdm-v:deadbeef".to_string(),
            msg_id: 42,
            ts_ms: 1_800_000_000_000,
            ttl_ms: 5_000,
            suite_id: SUITE_X25519,
            sig_alg: SIG_ALG_ED25519,
            kem_blob: vec![0x11; 32],
            ciphertext: b"192.168.1.5:50000".to_vec(),
        };
        let wire = env.encode().unwrap();
        assert_eq!(SignalEnvelope::decode(&wire).unwrap(), env);
    }

    #[test]
    fn x25519_reply_verify_and_decrypt_roundtrip() {
        let mut rng = rand::rngs::OsRng;
        let ctrl_sk = BoxSecretKey::generate(&mut rng);
        let ctrl_pk = *ctrl_sk.public_key().as_bytes();
        let host_ephem_sk = BoxSecretKey::generate(&mut rng);
        let host_ephem_pk = *host_ephem_sk.public_key().as_bytes();
        let host_sign_sk = SigningKey::generate(&mut rng);
        let host_sign_pk = host_sign_sk.verifying_key().to_bytes();

        // Build SVR2 plaintext with zero relay ticket + 2 direct endpoints
        let eps = b"tcp://192.168.0.10:51234,tcp://198.18.0.9:51235";
        let mut plain = Vec::new();
        plain.extend_from_slice(&V2_REPLY_PLAIN_MAGIC);
        plain.extend_from_slice(&0u16.to_le_bytes()); // no ticket
        plain.extend_from_slice(&(eps.len() as u16).to_le_bytes());
        plain.extend_from_slice(eps);

        let mut nonce_bytes = [0u8; 24];
        rng.fill_bytes(&mut nonce_bytes);
        let sbox = SalsaBox::new(&BoxPublicKey::from(ctrl_pk), &host_ephem_sk);
        let sealed = sbox
            .encrypt(Nonce::from_slice(&nonce_bytes), plain.as_slice())
            .unwrap();
        let mut ct = Vec::with_capacity(24 + sealed.len());
        ct.extend_from_slice(&nonce_bytes);
        ct.extend_from_slice(&sealed);

        let transcript = build_reply_sig_payload(
            "sdm-v:1",
            "host-1",
            999,
            &ctrl_pk,
            &host_ephem_pk,
            &ct,
        );
        let sig = host_sign_sk.sign(&transcript);

        let mut kem_blob = Vec::with_capacity(REPLY_KEM_BLOB_LEN);
        kem_blob.extend_from_slice(&host_ephem_pk);
        kem_blob.extend_from_slice(&host_sign_pk);
        kem_blob.extend_from_slice(&sig.to_bytes());

        let reply = SignalEnvelope {
            to_id: "sdm-v:1".to_string(),
            from_id: "host-1".to_string(),
            msg_id: 1000,
            ts_ms: 1000,
            ttl_ms: 5_000,
            suite_id: SUITE_X25519,
            sig_alg: SIG_ALG_ED25519,
            kem_blob,
            ciphertext: ct,
        };

        let (decoded, verified_pk) =
            open_x25519_host_reply("sdm-v:1", "host-1", 999, &ctrl_pk, &ctrl_sk, &reply).unwrap();
        assert_eq!(verified_pk, host_sign_pk);
        assert!(decoded.ticket.is_none());
        // Fake-IP 198.18.0.9 must be filtered out
        let filtered = extract_tcp_candidates(&decoded.direct_endpoints);
        assert_eq!(filtered, vec!["192.168.0.10:51234"]);
    }

    #[test]
    fn online_query_frame_roundtrip_and_fake_ip_filter() {
        let ids = vec!["178777368".to_string(), "196496137".to_string()];
        let mut frame = encode_query_online_frame(&ids);
        assert_eq!(frame[0], FRAME_QUERY_ONLINE);
        frame[0] = FRAME_ONLINE_RESULT;
        assert_eq!(decode_online_result_frame(&frame).unwrap(), ids);

        assert!(is_fake_tun_ip("198.18.0.1".parse().unwrap()));
        assert!(is_fake_tun_ip("198.19.255.254".parse().unwrap()));
        assert!(!is_fake_tun_ip("192.168.1.10".parse().unwrap()));
        assert!(!is_fake_tun_ip("10.0.2.2".parse().unwrap()));
    }
}
