//! Clean-room MPL-2.0 viewer-only `Solunar Signal v2` (SSV2) & `BYOR Relay v2` client.
//!
//! Interoperates with SolunarDesk 1.0.x desktop hosts over:
//! - `wss://` (TLS 1.2/1.3 via pure-Rust `rustls` + `webpki-roots` on port 443)
//! - `ws://` (plaintext WebSocket)
//! - `tcp://` / `host:port` (length-prefixed TCP, default port 21126)
//!
//! Establishes zero-relay direct TCP sessions (IPv4 + IPv6 concurrent race) first,
//! falling back to `BYOR Relay v2` (`0x11` pairing) when the host supplies a `RelayTicket`.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use crypto_box::aead::Aead;
use crypto_box::{Nonce, PublicKey as BoxPublicKey, SalsaBox, SecretKey as BoxSecretKey};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::RngCore;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{lookup_host, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::framing::ProtocolTcpStream;
use crate::kernel::{TransportKind, DEFAULT_DIRECT_PORT, DEFAULT_RENDEZVOUS_PORT};
use crate::signal::{EstablishedTransport, SignalError};
use crate::slnp_transport::{Direction, PqcClientState, PQC_SERVER_HELLO_LEN, SUITE_X25519_MLKEM768};

pub const DEFAULT_SIGNAL_V2_URL: &str = "wss://solunardesk.chuakhunngan.uk/v2";
const LEGACY_DEFAULT_SIGNAL_V2_URL: &str = "wss://solunardesk.chuakhunngan.uk";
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
const MAX_RELAY_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;

const FRAME_REGISTER: u8 = 0x01;
const FRAME_ENVELOPE: u8 = 0x02;
const FRAME_OFFLINE: u8 = 0x03;
const FRAME_PING: u8 = 0x04;
const FRAME_PONG: u8 = 0x05;
const FRAME_QUERY_ONLINE: u8 = 0x06;
const FRAME_ONLINE_RESULT: u8 = 0x07;
const FRAME_AUTH_CHALLENGE: u8 = 0x08;
const FRAME_REGISTER_OK: u8 = 0x09;
const FRAME_REGISTER_ERR: u8 = 0x0a;
const FRAME_REGISTER_AUTH: u8 = 0x0b;

const RELAY_CLIENT_PAIR: u8 = 0x11;
const RELAY_OK: u8 = 0x00;

const REG_SIG_DOMAIN: &[u8] = b"SOLUNAR_SIG_V2_REG:";
const REG_ACCESS_DOMAIN: &[u8] = b"SOLUNAR_SIG_V2_ACCESS:";
const REPLY_SIG_DOMAIN: &[u8] = b"SOLUNAR_SIG_V2_REPLY:";
const REPLY_SIG_DOMAIN_AGILE: &[u8] = b"SOLUNAR_SIG_V2_REPLY_AGILE:";
const REPLY_KEM_MAGIC: [u8; 4] = *b"SRPY";
const REPLY_KEM_BLOB_LEN: usize = 32 + 32 + 64;
const V2_REPLY_PLAIN_MAGIC: [u8; 4] = *b"SVR2";

const V2_CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const V2_REPLY_TIMEOUT: Duration = Duration::from_secs(10);
const V2_DIRECT_TCP_TIMEOUT: Duration = Duration::from_millis(2400);
const V2_SLNP_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const DIRECT_TCP_HEADSTART_DELAY: Duration = Duration::from_millis(250);
const WAN_DIRECT_WITH_RELAY_BUDGET: Duration = Duration::from_secs(4);
const SIGNAL_REQ_TTL_MS: u32 = 15_000;
const V2_QUERY_TIMEOUT: Duration = Duration::from_secs(4);
const WSS_RETRY_BACKOFF: Duration = Duration::from_millis(300);
const FAST_DIRECT_RETRY_THRESHOLD: Duration = Duration::from_secs(7);

const STALLED_DIRECT_IP_TTL: Duration = Duration::from_secs(600);
const VERIFIED_DIRECT_IP_TTL: Duration = Duration::from_secs(1800);
const ONLINE_QUERY_CACHE_TTL: Duration = Duration::from_secs(20);
const ONLINE_QUERY_OFFLINE_CACHE_TTL: Duration = Duration::from_secs(5);
const DIRECT_ONLINE_PROBE_TIMEOUT: Duration = Duration::from_millis(600);

// ---------------------------------------------------------------------------
// TOFU Host Ed25519 Identity Key Pinning & Direct IP / Presence Caches
// ---------------------------------------------------------------------------

static HOST_PK_PINS: OnceLock<Mutex<HashMap<String, [u8; 32]>>> = OnceLock::new();
static STALLED_DIRECT_IPS: OnceLock<Mutex<HashMap<String, Vec<(IpAddr, Instant)>>>> =
    OnceLock::new();
static VERIFIED_DIRECT_IPS: OnceLock<Mutex<HashMap<String, (IpAddr, Instant)>>> = OnceLock::new();
static ONLINE_QUERY_CACHE: OnceLock<Mutex<HashMap<String, (Vec<String>, Instant, Duration)>>> =
    OnceLock::new();

fn normalize_peer_key(peer_id: &str) -> String {
    peer_id
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
}

#[inline]
fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

pub(crate) fn verify_or_pin_host_pk(peer_id: &str, pk: &[u8; 32]) -> Result<(), SignalError> {
    let key = normalize_peer_key(peer_id);
    if key.is_empty() {
        return Ok(());
    }
    let map = HOST_PK_PINS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pinned) = guard.get(&key) {
        if !ct_eq_32(pinned, pk) {
            return Err(SignalError::PeerRejected(
                "Host Ed25519 identity key mismatch (TOFU pinning rejected potential MITM)"
                    .to_string(),
            ));
        }
    } else {
        guard.insert(key, *pk);
    }
    Ok(())
}

/// Clears any TOFU-pinned Ed25519 identity key for `peer_id` (e.g. when a host is removed or reinstalled).
pub fn clear_pinned_host_key(peer_id: &str) {
    let key = normalize_peer_key(peer_id);
    if key.is_empty() {
        return;
    }
    if let Some(map) = HOST_PK_PINS.get() {
        if let Ok(mut guard) = map.lock() {
            guard.remove(&key);
        }
    }
}

pub(crate) fn compute_register_access_mac(
    secret: &str,
    id: &str,
    nonce: &[u8; 32],
    pk: &[u8; 32],
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(REG_ACCESS_DOMAIN);
    h.update((secret.len() as u32).to_le_bytes());
    h.update(secret.as_bytes());
    h.update((id.len() as u16).to_le_bytes());
    h.update(id.as_bytes());
    h.update(nonce);
    h.update(pk);
    h.finalize().into()
}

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
    if s.is_empty()
        || s.eq_ignore_ascii_case(LEGACY_DEFAULT_SIGNAL_V2_URL)
        || s.eq_ignore_ascii_case("wss://solunardesk.chuakhunngan.uk/")
    {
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

pub(crate) fn build_register_sig_payload(id: &str, nonce: &[u8; 32], pk: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(REG_SIG_DOMAIN.len() + 2 + id.len() + 32 + 32);
    out.extend_from_slice(REG_SIG_DOMAIN);
    put_u16_le(&mut out, id.as_bytes());
    out.extend_from_slice(nonce);
    out.extend_from_slice(pk);
    out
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

fn build_agile_reply_sig_payload(
    suite_id: u8,
    from_id: &str,
    host_id: &str,
    msg_id: u64,
    req_kem_blob: &[u8],
    resp_kem_blob: &[u8],
    ciphertext: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        REPLY_SIG_DOMAIN_AGILE.len()
            + 1
            + 2 + from_id.len()
            + 2 + host_id.len()
            + 8
            + 4 + req_kem_blob.len()
            + 4 + resp_kem_blob.len()
            + 4 + ciphertext.len(),
    );
    out.extend_from_slice(REPLY_SIG_DOMAIN_AGILE);
    out.push(suite_id);
    put_u16_le(&mut out, from_id.as_bytes());
    put_u16_le(&mut out, host_id.as_bytes());
    out.extend_from_slice(&msg_id.to_le_bytes());
    out.extend_from_slice(&(req_kem_blob.len() as u32).to_le_bytes());
    out.extend_from_slice(req_kem_blob);
    out.extend_from_slice(&(resp_kem_blob.len() as u32).to_le_bytes());
    out.extend_from_slice(resp_kem_blob);
    out.extend_from_slice(&(ciphertext.len() as u32).to_le_bytes());
    out.extend_from_slice(ciphertext);
    out
}

/// Verifies the host's Ed25519 signature over the crypto-agile Signal v2 reply transcript
/// and decrypts the `SVR2` reply payload with FIPS 203 (`X25519 + ML-KEM-768`) + AES-256-GCM.
pub(crate) fn open_pqc_host_reply(
    req_from_id: &str,
    expected_host_id: &str,
    req_msg_id: u64,
    pqc_client: &PqcClientState,
    reply: &SignalEnvelope,
) -> Result<(V2ReplyPayload, [u8; 32]), SignalError> {
    if reply.from_id != expected_host_id || reply.to_id != req_from_id {
        return Err(SignalError::PeerRejected(format!(
            "signal v2 reply routing mismatch (from={}, to={})",
            reply.from_id, reply.to_id
        )));
    }
    if reply.suite_id != SUITE_X25519_MLKEM768 {
        return Err(SignalError::PeerRejected(format!(
            "signal v2 reply suite mismatch (expected {}, got {})",
            SUITE_X25519_MLKEM768, reply.suite_id
        )));
    }
    let expected_len = REPLY_KEM_MAGIC.len() + PQC_SERVER_HELLO_LEN + 32 + 64;
    if !reply.kem_blob.starts_with(&REPLY_KEM_MAGIC) || reply.kem_blob.len() != expected_len {
        return Err(SignalError::PeerRejected(format!(
            "signal v2 invalid FIPS 203 reply kem_blob (len={}, expected {expected_len})",
            reply.kem_blob.len()
        )));
    }
    let sh_start = REPLY_KEM_MAGIC.len();
    let sh_end = sh_start + PQC_SERVER_HELLO_LEN;
    let pk_end = sh_end + 32;
    let server_hello = &reply.kem_blob[sh_start..sh_end];
    let mut host_sign_pk = [0u8; 32];
    host_sign_pk.copy_from_slice(&reply.kem_blob[sh_end..pk_end]);
    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&reply.kem_blob[pk_end..]);

    let vk = VerifyingKey::from_bytes(&host_sign_pk)
        .map_err(|_| SignalError::PeerRejected("invalid host Ed25519 key".to_string()))?;
    let sig = Signature::from_bytes(&sig_bytes);
    let transcript = build_agile_reply_sig_payload(
        SUITE_X25519_MLKEM768,
        req_from_id,
        expected_host_id,
        req_msg_id,
        &pqc_client.client_hello,
        server_hello,
        &reply.ciphertext,
    );
    vk.verify(&transcript, &sig)
        .map_err(|_| SignalError::PeerRejected("host Signal v2 PQC signature invalid".to_string()))?;
    verify_or_pin_host_pk(expected_host_id, &host_sign_pk)?;

    let km = pqc_client
        .finish(server_hello)
        .map_err(|_| SignalError::PeerRejected("signal v2 FIPS 203 decaps failed".to_string()))?;
    let plain = km
        .cipher_for(Direction::ServerToClient)
        .open(0, req_msg_id, SUITE_X25519_MLKEM768, &reply.ciphertext)
        .map_err(|_| SignalError::PeerRejected("signal v2 FIPS 203 decrypt failed".to_string()))?;
    let decoded = V2ReplyPayload::decode(&plain)
        .map_err(|e| SignalError::PeerRejected(format!("signal v2 payload decode: {e}")))?;
    Ok((decoded, host_sign_pk))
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
    verify_or_pin_host_pk(expected_host_id, &host_sign_pk)?;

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
        write_ws_client_frame(&mut self.io, opcode, payload).await
    }

    async fn recv_message(&mut self) -> Result<Vec<u8>, SignalError> {
        self.recv_message_with_cap(MAX_ENVELOPE_BYTES + 1024).await
    }

    async fn recv_message_with_cap(&mut self, max_len: usize) -> Result<Vec<u8>, SignalError> {
        self.read_buf.clear();
        loop {
            let (fin, opcode, data) = read_ws_frame(&mut self.io, max_len).await?;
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
                    if self.read_buf.len().saturating_add(data.len()) > max_len {
                        return Err(SignalError::PeerRejected(
                            "WSS fragmented message exceeds cap".to_string(),
                        ));
                    }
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

async fn write_ws_client_frame<W: AsyncWrite + Unpin>(
    io: &mut W,
    opcode: u8,
    payload: &[u8],
) -> Result<(), SignalError> {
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
    io.write_all(&frame).await?;
    io.flush().await?;
    Ok(())
}

async fn read_ws_frame<R: AsyncRead + Unpin>(
    io: &mut R,
    max_len: usize,
) -> Result<(bool, u8, Vec<u8>), SignalError> {
    let mut hdr = [0u8; 2];
    io.read_exact(&mut hdr).await?;
    let fin = (hdr[0] & 0x80) != 0;
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let len_code = hdr[1] & 0x7F;
    let payload_len: usize = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut ext = [0u8; 2];
            io.read_exact(&mut ext).await?;
            u16::from_be_bytes(ext) as usize
        }
        _ => {
            let mut ext = [0u8; 8];
            io.read_exact(&mut ext).await?;
            u64::from_be_bytes(ext) as usize
        }
    };
    if payload_len > max_len {
        return Err(SignalError::PeerRejected(
            "WSS frame exceeds size cap".to_string(),
        ));
    }
    let mask = if masked {
        let mut m = [0u8; 4];
        io.read_exact(&mut m).await?;
        Some(m)
    } else {
        None
    };
    let mut data = vec![0u8; payload_len];
    if payload_len > 0 {
        io.read_exact(&mut data).await?;
    }
    if let Some(m) = mask {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    Ok((fin, opcode, data))
}

fn bridge_ws_to_duplex<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    ws: MiniWs<S>,
) -> ProtocolTcpStream {
    let (client_end, bridge_end) = tokio::io::duplex(256 * 1024);
    let (mut bridge_rd, mut bridge_wr) = tokio::io::split(bridge_end);
    let (mut ws_rd, mut ws_wr) = tokio::io::split(ws.io);

    let (pong_tx, mut pong_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(8);

    // Pump local client writes -> masked WS binary frames (plus pongs).
    let tx_task = tokio::spawn(async move {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            tokio::select! {
                biased;
                Some(pong_payload) = pong_rx.recv() => {
                    if write_ws_client_frame(&mut ws_wr, 0xA, &pong_payload).await.is_err() {
                        break;
                    }
                }
                res = bridge_rd.read(&mut buf) => {
                    match res {
                        Ok(0) | Err(_) => {
                            let _ = write_ws_client_frame(&mut ws_wr, 0x8, &[]).await;
                            break;
                        }
                        Ok(n) => {
                            if write_ws_client_frame(&mut ws_wr, 0x2, &buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        }
    });

    // Pump incoming WS binary frames -> local client reader.
    tokio::spawn(async move {
        let mut frag_buf = Vec::new();
        loop {
            match read_ws_frame(&mut ws_rd, MAX_RELAY_WS_FRAME_BYTES).await {
                Ok((fin, opcode, data)) => match opcode {
                    0x9 => {
                        let _ = pong_tx.try_send(data);
                    }
                    0xA => continue,
                    0x8 => break,
                    0x0 | 0x1 | 0x2 => {
                        if fin && frag_buf.is_empty() {
                            if !data.is_empty() && bridge_wr.write_all(&data).await.is_err() {
                                break;
                            }
                        } else {
                            if frag_buf.len().saturating_add(data.len()) > MAX_RELAY_WS_FRAME_BYTES {
                                break;
                            }
                            frag_buf.extend_from_slice(&data);
                            if fin {
                                if !frag_buf.is_empty()
                                    && bridge_wr.write_all(&frag_buf).await.is_err()
                                {
                                    break;
                                }
                                frag_buf.clear();
                            }
                        }
                    }
                    _ => continue,
                },
                Err(_) => break,
            }
        }
        let _ = bridge_wr.shutdown().await;
        tx_task.abort();
    });

    ProtocolTcpStream::from_duplex(client_end, SocketAddr::from(([127, 0, 0, 1], 0)))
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

    async fn connect_with_retry(endpoint: &str) -> Result<Self, SignalError> {
        match Self::connect(endpoint).await {
            Ok(c) => Ok(c),
            Err(_) => {
                tokio::time::sleep(WSS_RETRY_BACKOFF).await;
                Self::connect(endpoint).await
            }
        }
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

    async fn recv_raw_ws_binary(&mut self) -> Result<Vec<u8>, SignalError> {
        match self {
            Self::Ws(ws) => ws.recv_message().await,
            Self::Wss(ws) => ws.recv_message().await,
            Self::Tcp(_) => Err(SignalError::PeerRejected(
                "expected WebSocket transport".to_string(),
            )),
        }
    }

    async fn write_register(&mut self, id: &str, access_secret: &str) -> Result<(), SignalError> {
        // 1) Request fresh 32-byte auth challenge nonce.
        self.send_binary(&[FRAME_AUTH_CHALLENGE]).await?;

        // 2) Read [FRAME_AUTH_CHALLENGE][32B nonce], skipping keepalive pongs.
        let nonce: [u8; 32] = timeout(V2_REPLY_TIMEOUT, async {
            loop {
                match self {
                    Self::Tcp(s) => {
                        let tag = s.read_u8().await?;
                        match tag {
                            FRAME_PONG => continue,
                            FRAME_AUTH_CHALLENGE => {
                                let mut n = [0u8; 32];
                                s.read_exact(&mut n).await?;
                                return Ok(n);
                            }
                            other => {
                                return Err(SignalError::PeerRejected(format!(
                                    "unexpected signal v2 auth challenge tag {other:#x}"
                                )));
                            }
                        }
                    }
                    Self::Ws(ws) => {
                        let data = ws.recv_message().await?;
                        if data.is_empty() || data == b"pong" || data[0] == FRAME_PONG {
                            continue;
                        }
                        if data[0] == FRAME_AUTH_CHALLENGE && data.len() == 33 {
                            let mut n = [0u8; 32];
                            n.copy_from_slice(&data[1..33]);
                            return Ok(n);
                        }
                        return Err(SignalError::PeerRejected(format!(
                            "unexpected WSS auth challenge frame tag={:#x} len={}",
                            data[0],
                            data.len()
                        )));
                    }
                    Self::Wss(ws) => {
                        let data = ws.recv_message().await?;
                        if data.is_empty() || data == b"pong" || data[0] == FRAME_PONG {
                            continue;
                        }
                        if data[0] == FRAME_AUTH_CHALLENGE && data.len() == 33 {
                            let mut n = [0u8; 32];
                            n.copy_from_slice(&data[1..33]);
                            return Ok(n);
                        }
                        return Err(SignalError::PeerRejected(format!(
                            "unexpected WSS auth challenge frame tag={:#x} len={}",
                            data[0],
                            data.len()
                        )));
                    }
                }
            }
        })
        .await
        .map_err(|_| SignalError::Timeout)??;

        // 3) Sign registration transcript with ephemeral viewer Ed25519 key.
        let sk = SigningKey::generate(&mut rand::rngs::OsRng);
        let pk = sk.verifying_key().to_bytes();
        let sig_payload = build_register_sig_payload(id, &nonce, &pk);
        let sig = sk.sign(&sig_payload);

        // 4) Send authenticated registration:
        //    - FRAME_REGISTER_AUTH (0x0b) + 32B access_mac when access_secret is configured
        //    - FRAME_REGISTER (0x01) otherwise
        let trimmed_secret = access_secret.trim();
        let mut frame = Vec::with_capacity(
            3 + id.len() + 32 + 64 + if trimmed_secret.is_empty() { 0 } else { 32 },
        );
        if trimmed_secret.is_empty() {
            frame.push(FRAME_REGISTER);
        } else {
            frame.push(FRAME_REGISTER_AUTH);
        }
        frame.extend_from_slice(&(id.len() as u16).to_be_bytes());
        frame.extend_from_slice(id.as_bytes());
        frame.extend_from_slice(&pk);
        frame.extend_from_slice(&sig.to_bytes());
        if !trimmed_secret.is_empty() {
            let mac = compute_register_access_mac(trimmed_secret, id, &nonce, &pk);
            frame.extend_from_slice(&mac);
        }
        self.send_binary(&frame).await?;

        // 5) Wait for server confirmation (FRAME_REGISTER_OK / FRAME_REGISTER_ERR).
        timeout(V2_REPLY_TIMEOUT, async {
            loop {
                match self {
                    Self::Tcp(s) => {
                        let tag = s.read_u8().await?;
                        match tag {
                            FRAME_PONG => continue,
                            FRAME_REGISTER_OK => return Ok(()),
                            FRAME_REGISTER_ERR => {
                                return Err(SignalError::PeerRejected(
                                    "signal v2 server rejected authenticated registration".to_string(),
                                ));
                            }
                            other => {
                                return Err(SignalError::PeerRejected(format!(
                                    "unexpected signal v2 register ack tag {other:#x}"
                                )));
                            }
                        }
                    }
                    Self::Ws(ws) => {
                        let data = ws.recv_message().await?;
                        if data.is_empty() || data == b"pong" || data[0] == FRAME_PONG {
                            continue;
                        }
                        match data[0] {
                            FRAME_REGISTER_OK => return Ok(()),
                            FRAME_REGISTER_ERR => {
                                return Err(SignalError::PeerRejected(
                                    "signal v2 server rejected authenticated registration".to_string(),
                                ));
                            }
                            other => {
                                return Err(SignalError::PeerRejected(format!(
                                    "unexpected WSS register ack tag {other:#x}"
                                )));
                            }
                        }
                    }
                    Self::Wss(ws) => {
                        let data = ws.recv_message().await?;
                        if data.is_empty() || data == b"pong" || data[0] == FRAME_PONG {
                            continue;
                        }
                        match data[0] {
                            FRAME_REGISTER_OK => return Ok(()),
                            FRAME_REGISTER_ERR => {
                                return Err(SignalError::PeerRejected(
                                    "signal v2 server rejected authenticated registration".to_string(),
                                ));
                            }
                            other => {
                                return Err(SignalError::PeerRejected(format!(
                                    "unexpected WSS register ack tag {other:#x}"
                                )));
                            }
                        }
                    }
                }
            }
        })
        .await
        .map_err(|_| SignalError::Timeout)??;

        Ok(())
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

fn split_direct_and_relay_errors(endpoints: &[String]) -> (Vec<String>, Vec<String>) {
    let mut direct = Vec::new();
    let mut relay_errors = Vec::new();
    for ep in endpoints {
        let trimmed = ep.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reason) = trimmed.strip_prefix("relay_err:") {
            let r = reason.trim();
            if !r.is_empty() && !relay_errors.iter().any(|x| x == r) {
                relay_errors.push(r.to_string());
            }
        } else {
            direct.push(trimmed.to_string());
        }
    }
    (direct, relay_errors)
}

fn parse_endpoint_wan_ip(ep: &str) -> Option<IpAddr> {
    let raw = ep
        .strip_prefix("udp://")
        .or_else(|| ep.strip_prefix("tcp://"))
        .unwrap_or(ep)
        .trim();
    let sa = raw.parse::<SocketAddr>().ok()?;
    let ip = crate::stun_punch::normalize_ip(sa.ip());
    if ip.is_unspecified()
        || ip.is_loopback()
        || crate::stun_punch::is_lan_ip(ip)
        || is_fake_tun_ip(ip)
    {
        return None;
    }
    Some(ip)
}

fn record_verified_direct_ip(peer_id: &str, ip: IpAddr) {
    let ip = crate::stun_punch::normalize_ip(ip);
    if ip.is_unspecified() || ip.is_loopback() || crate::stun_punch::is_lan_ip(ip) {
        return;
    }
    let key = normalize_peer_key(peer_id);
    if key.is_empty() {
        return;
    }
    let verified = VERIFIED_DIRECT_IPS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = verified.lock() {
        guard.insert(key.clone(), (ip, Instant::now()));
    }
    if let Some(stalled) = STALLED_DIRECT_IPS.get() {
        if let Ok(mut guard) = stalled.lock() {
            if let Some(list) = guard.get_mut(&key) {
                list.retain(|(s_ip, _)| *s_ip != ip);
            }
        }
    }
}

fn record_stalled_direct_ips(peer_id: &str, ips: &[IpAddr]) {
    let key = normalize_peer_key(peer_id);
    if key.is_empty() || ips.is_empty() {
        return;
    }
    let now = Instant::now();
    let stalled = STALLED_DIRECT_IPS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = stalled.lock() {
        let entry = guard.entry(key).or_default();
        entry.retain(|(_, ts)| now.duration_since(*ts) < STALLED_DIRECT_IP_TTL);
        for &raw in ips {
            let ip = crate::stun_punch::normalize_ip(raw);
            if ip.is_unspecified() || ip.is_loopback() || crate::stun_punch::is_lan_ip(ip) {
                continue;
            }
            if let Some(existing) = entry.iter_mut().find(|(s_ip, _)| *s_ip == ip) {
                existing.1 = now;
            } else {
                entry.push((ip, now));
            }
        }
    }
}

fn prioritize_and_filter_wan_candidates(
    peer_id: &str,
    endpoints: Vec<String>,
    has_relay: bool,
) -> Vec<String> {
    let key = normalize_peer_key(peer_id);
    if key.is_empty() || endpoints.is_empty() {
        return endpoints;
    }
    let now = Instant::now();
    let verified_ip = VERIFIED_DIRECT_IPS.get().and_then(|m| {
        m.lock().ok().and_then(|mut g| {
            let entry = g.get(&key).copied();
            match entry {
                Some((ip, ts)) if now.duration_since(ts) < VERIFIED_DIRECT_IP_TTL => Some(ip),
                Some(_) => {
                    g.remove(&key);
                    None
                }
                None => None,
            }
        })
    });
    let stalled_ips: Vec<IpAddr> = STALLED_DIRECT_IPS
        .get()
        .and_then(|m| {
            m.lock().ok().map(|mut g| {
                if let Some(list) = g.get_mut(&key) {
                    list.retain(|(_, ts)| now.duration_since(*ts) < STALLED_DIRECT_IP_TTL);
                    list.iter().map(|(ip, _)| *ip).collect()
                } else {
                    Vec::new()
                }
            })
        })
        .unwrap_or_default();

    let mut filtered: Vec<String> = endpoints
        .iter()
        .filter(|ep| {
            if let Some(wan_ip) = parse_endpoint_wan_ip(ep) {
                !stalled_ips.contains(&wan_ip)
            } else {
                true
            }
        })
        .cloned()
        .collect();

    // If every candidate was marked stalled and we have no relay fallback, keep them all.
    if filtered.is_empty() && !has_relay {
        filtered = endpoints;
    }

    if let Some(vip) = verified_ip {
        filtered.sort_by_key(|ep| {
            if let Some(wan_ip) = parse_endpoint_wan_ip(ep) {
                if wan_ip == vip {
                    0u8
                } else {
                    1u8
                }
            } else {
                0u8 // Keep LAN candidates alongside/ahead of WAN
            }
        });
    }
    filtered
}

async fn connect_byor_relay_v2(
    peer_id: &str,
    ticket: &RelayTicket,
) -> Result<ProtocolTcpStream, SignalError> {
    let ep = ticket.endpoint.trim();
    if ep.starts_with("wss://") || ep.starts_with("ws://") {
        let mut conn = V2Conn::connect_with_retry(ep).await?;
        let mut pair = Vec::with_capacity(1 + 2 + peer_id.len() + 8 + ticket.token.len());
        pair.push(RELAY_CLIENT_PAIR);
        pair.extend_from_slice(&(peer_id.len() as u16).to_be_bytes());
        pair.extend_from_slice(peer_id.as_bytes());
        pair.extend_from_slice(&ticket.expires_at_ms.to_be_bytes());
        pair.extend_from_slice(&ticket.token);
        conn.send_binary(&pair).await?;

        let status = timeout(V2_REPLY_TIMEOUT, conn.recv_raw_ws_binary())
            .await
            .map_err(|_| SignalError::Timeout)??;
        if status.len() != 1 || status[0] != RELAY_OK {
            let code = status.first().copied().unwrap_or(0xFF);
            return Err(SignalError::RelayRefused(format!(
                "Solunar Relay v2 (WS) rejected pairing (status={code})"
            )));
        }
        return match conn {
            V2Conn::Ws(ws) => Ok(bridge_ws_to_duplex(ws)),
            V2Conn::Wss(ws) => Ok(bridge_ws_to_duplex(ws)),
            V2Conn::Tcp(_) => unreachable!(),
        };
    }

    let target = ep.strip_prefix("tcp://").unwrap_or(ep).trim();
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

enum SingleAttemptOutcome {
    Connected(EstablishedTransport),
    Offline,
    DirectUnreachableNoRelay { detail: String, retryable: bool },
}

async fn try_establish_signal_v2_once(
    peer_id: &str,
    endpoint: &str,
    signal_key: &str,
    force_relay: bool,
) -> Result<SingleAttemptOutcome, SignalError> {
    let local_signal = is_local_signal_endpoint(endpoint);

    let (conn_res, prepared_udp) = if force_relay {
        (V2Conn::connect_with_retry(endpoint).await, None)
    } else {
        tokio::join!(
            V2Conn::connect_with_retry(endpoint),
            crate::stun_punch::prepare_udp_punch(local_signal),
        )
    };
    let mut conn = conn_res?;

    let msg_id = now_ms();
    let mut rng = rand::rngs::OsRng;
    let base_tag: u32 = rng.next_u32();
    let rand_tag: u32 = rng.next_u32();
    // Contains `:c:` so the Signal v2 server treats this viewer ID as ephemeral
    // and never inserts it into its persistent ID ownership table.
    let viewer_id = format!("sdm-{base_tag:08x}:c:{rand_tag:08x}");
    conn.write_register(&viewer_id, signal_key).await?;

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

    // Prefer FIPS 203 hybrid X25519 + ML-KEM-768 (matching SolunarDesk 1.0.x default),
    // with automatic classical X25519 fallback.
    let pqc_client = PqcClientState::new().ok();
    let (suite_id, kem_blob, classical_keys) = match pqc_client.as_ref() {
        Some(pqc) => (SUITE_X25519_MLKEM768, pqc.client_hello.clone(), None),
        None => {
            let ctrl_sk = BoxSecretKey::generate(&mut rng);
            let ctrl_pk = *ctrl_sk.public_key().as_bytes();
            (SUITE_X25519, ctrl_pk.to_vec(), Some((ctrl_pk, ctrl_sk)))
        }
    };

    let req = SignalEnvelope {
        to_id: peer_id.to_string(),
        from_id: viewer_id.clone(),
        msg_id,
        ts_ms: msg_id,
        ttl_ms: SIGNAL_REQ_TTL_MS,
        suite_id,
        sig_alg: SIG_ALG_ED25519,
        kem_blob,
        ciphertext: controller_udp_csv.into_bytes(),
    };
    conn.write_envelope(&req).await?;

    let reply_opt = timeout(V2_REPLY_TIMEOUT, conn.read_envelope_or_offline())
        .await
        .map_err(|_| SignalError::Timeout)??;
    let Some(reply) = reply_opt else {
        return Ok(SingleAttemptOutcome::Offline);
    };

    let (payload, host_sign_pk) = match (pqc_client.as_ref(), classical_keys.as_ref()) {
        (Some(pqc), _) => open_pqc_host_reply(&viewer_id, peer_id, msg_id, pqc, &reply)?,
        (None, Some((ctrl_pk, ctrl_sk))) => {
            open_x25519_host_reply(&viewer_id, peer_id, msg_id, ctrl_pk, ctrl_sk, &reply)?
        }
        (None, None) => unreachable!(),
    };

    let relay_ticket = payload
        .ticket
        .filter(|t| !t.endpoint.trim().is_empty() && !t.token.is_empty());
    let (raw_direct, relay_errors) = split_direct_and_relay_errors(&payload.direct_endpoints);
    let prioritized_direct =
        prioritize_and_filter_wan_candidates(peer_id, raw_direct, relay_ticket.is_some());

    if !force_relay {
        let udp_candidates = extract_udp_candidates(&prioritized_direct);
        let tcp_candidates = extract_tcp_candidates(&prioritized_direct);
        let tried_wan_ips: Vec<IpAddr> = prioritized_direct
            .iter()
            .filter_map(|ep| parse_endpoint_wan_ip(ep))
            .collect();

        let has_udp = prepared_udp.is_some() && !udp_candidates.is_empty();
        let has_tcp = !tcp_candidates.is_empty();

        if has_udp || has_tcp {
            let direct_fut = async move {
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
                                        return Some(est);
                                    }
                                }
                                res = &mut tcp_fut, if !tcp_done => {
                                    tcp_done = true;
                                    if let Some(est) = res {
                                        return Some(est);
                                    }
                                }
                            }
                        }
                        None
                    }
                    (Some(prep), true, false) => {
                        try_udp_slnp_direct(prep, udp_candidates, host_sign_pk).await
                    }
                    (_, false, true) => {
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
                    }
                    _ => None,
                }
            };

            if let Some(ticket) = relay_ticket {
                // Make-Before-Abort Relay race (Desktop 1.0.1 parity): direct UDP/SLNP and
                // direct TCP get a 4s head-start; if still connecting at t=4s, dial BYOR
                // Relay v2 in parallel without aborting in-flight direct P2P.
                let mut direct_fut = Box::pin(direct_fut);
                let budget = tokio::time::sleep(WAN_DIRECT_WITH_RELAY_BUDGET);
                tokio::pin!(budget);
                let direct_done_before_budget = tokio::select! {
                    res = &mut direct_fut => {
                        if let Some(est) = res {
                            if let Some(&first_ip) = tried_wan_ips.first() {
                                record_verified_direct_ip(peer_id, first_ip);
                            }
                            return Ok(SingleAttemptOutcome::Connected(est));
                        }
                        true
                    }
                    _ = &mut budget => false,
                };

                if direct_done_before_budget {
                    record_stalled_direct_ips(peer_id, &tried_wan_ips);
                    let stream = connect_byor_relay_v2(peer_id, &ticket).await?;
                    return Ok(SingleAttemptOutcome::Connected(EstablishedTransport {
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

                let relay_fut = connect_byor_relay_v2(peer_id, &ticket);
                tokio::pin!(relay_fut);
                let mut direct_done = false;
                let mut relay_done = false;
                let mut relay_err: Option<SignalError> = None;
                while !direct_done || !relay_done {
                    tokio::select! {
                        res = &mut direct_fut, if !direct_done => {
                            direct_done = true;
                            if let Some(est) = res {
                                if let Some(&first_ip) = tried_wan_ips.first() {
                                    record_verified_direct_ip(peer_id, first_ip);
                                }
                                return Ok(SingleAttemptOutcome::Connected(est));
                            }
                        }
                        res = &mut relay_fut, if !relay_done => {
                            relay_done = true;
                            match res {
                                Ok(stream) => {
                                    record_stalled_direct_ips(peer_id, &tried_wan_ips);
                                    return Ok(SingleAttemptOutcome::Connected(EstablishedTransport {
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
                                Err(e) => relay_err = Some(e),
                            }
                        }
                    }
                }
                record_stalled_direct_ips(peer_id, &tried_wan_ips);
                if let Some(e) = relay_err {
                    return Err(e);
                }
            } else if let Some(est) = direct_fut.await {
                if let Some(&first_ip) = tried_wan_ips.first() {
                    record_verified_direct_ip(peer_id, first_ip);
                }
                return Ok(SingleAttemptOutcome::Connected(est));
            } else {
                record_stalled_direct_ips(peer_id, &tried_wan_ips);
            }
        } else if let Some(ticket) = relay_ticket {
            let stream = connect_byor_relay_v2(peer_id, &ticket).await?;
            return Ok(SingleAttemptOutcome::Connected(EstablishedTransport {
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
    } else if let Some(ticket) = relay_ticket {
        let stream = connect_byor_relay_v2(peer_id, &ticket).await?;
        return Ok(SingleAttemptOutcome::Connected(EstablishedTransport {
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

    if !relay_errors.is_empty() {
        return Err(SignalError::RelayRefused(format!(
            "Direct P2P unreachable and host BYOR Relay v2 failed ({})",
            relay_errors.join(", ")
        )));
    }
    Ok(SingleAttemptOutcome::DirectUnreachableNoRelay {
        detail: "Direct UDP/SLNP and TCP candidates unreachable and host has no BYOR Relay v2"
            .to_string(),
        retryable: !force_relay,
    })
}

/// Viewer-only Signal v2 connection attempt:
/// 1) Pre-probes STUN & binds UDP sockets (IPv4 + optional global IPv6), attaching our
///    UDP candidates in the Signal v2 request envelope so SolunarDesk 1.0.1 punches back.
/// 2) Authenticates registration with `0x0b` access key MAC when `signal_key` is set, and
///    enforces TOFU Ed25519 host identity key pinning on reply verification.
/// 3) Races UDP hole punch + SLNP-over-UDP immediately against Direct TCP (250ms head-start),
///    with Make-Before-Abort BYOR Relay v2 (`wss://`/`ws://`/`tcp://`) and one fast retry
///    when direct-only punching fails in `< 7s`.
/// Returns `Ok(None)` if the peer is offline on Signal v2 (allowing clean fallback to legacy 0.6.5).
pub async fn try_establish_signal_v2(
    peer_id: &str,
    signal_server: &str,
    signal_key: &str,
    force_relay: bool,
) -> Result<Option<EstablishedTransport>, SignalError> {
    let endpoint = effective_signal_v2_endpoint(signal_server);
    let started = Instant::now();

    match try_establish_signal_v2_once(peer_id, &endpoint, signal_key, force_relay).await? {
        SingleAttemptOutcome::Connected(est) => Ok(Some(est)),
        SingleAttemptOutcome::Offline => Ok(None),
        SingleAttemptOutcome::DirectUnreachableNoRelay { detail, retryable } => {
            if retryable && started.elapsed() < FAST_DIRECT_RETRY_THRESHOLD {
                match try_establish_signal_v2_once(peer_id, &endpoint, signal_key, force_relay)
                    .await?
                {
                    SingleAttemptOutcome::Connected(est) => return Ok(Some(est)),
                    SingleAttemptOutcome::Offline => return Ok(None),
                    SingleAttemptOutcome::DirectUnreachableNoRelay { detail: d2, .. } => {
                        return Err(SignalError::Connect {
                            addr: peer_id.to_string(),
                            detail: d2,
                        });
                    }
                }
            }
            Err(SignalError::Connect {
                addr: peer_id.to_string(),
                detail,
            })
        }
    }
}

fn is_direct_ip_target(target: &str) -> bool {
    let s = target.trim();
    if s.is_empty() {
        return false;
    }
    if s.parse::<IpAddr>().is_ok() || s.parse::<SocketAddr>().is_ok() {
        return true;
    }
    if let Some((host, port_s)) = s.rsplit_once(':') {
        let host_clean = host.trim_matches(|c| c == '[' || c == ']');
        if !host_clean.is_empty() && port_s.parse::<u16>().is_ok() {
            return true;
        }
    }
    false
}

async fn probe_direct_ip_online(target: &str) -> bool {
    let trimmed = target.trim();
    let addrs: Vec<String> = if trimmed.parse::<SocketAddr>().is_ok()
        || (trimmed.starts_with('[') && trimmed.contains("]:"))
        || (trimmed.matches(':').count() == 1
            && trimmed
                .rsplit_once(':')
                .is_some_and(|(_, p)| p.parse::<u16>().is_ok()))
    {
        vec![trimmed.to_string()]
    } else if trimmed.parse::<std::net::Ipv6Addr>().is_ok() {
        vec![
            format!("[{trimmed}]:{DEFAULT_DIRECT_PORT}"),
            format!("[{trimmed}]:{DEFAULT_RENDEZVOUS_PORT}"),
        ]
    } else {
        vec![
            format!("{trimmed}:{DEFAULT_DIRECT_PORT}"),
            format!("{trimmed}:{DEFAULT_RENDEZVOUS_PORT}"),
        ]
    };

    let mut set = JoinSet::new();
    for addr in addrs {
        set.spawn(async move {
            matches!(
                timeout(DIRECT_ONLINE_PROBE_TIMEOUT, TcpStream::connect(&addr)).await,
                Ok(Ok(_))
            )
        });
    }
    while let Some(res) = set.join_next().await {
        if matches!(res, Ok(true)) {
            set.abort_all();
            return true;
        }
    }
    false
}

/// Real-time online peer query with in-memory TTL caching (`20s` when all queried peers are
/// online, `5s` when any peer is offline). Partitions direct-IP targets (concurrent TCP probe
/// on `21118`/`21116` or explicit port) from Signal v2 numeric peer IDs (`0x06` -> `0x07`).
pub async fn query_online_peers(
    signal_server: &str,
    ids: &[String],
) -> Result<Vec<String>, SignalError> {
    let mut normalized: Vec<String> = ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= MAX_ID_BYTES)
        .collect();
    if normalized.is_empty() {
        return Ok(Vec::new());
    }
    normalized.sort();
    normalized.dedup();
    normalized.truncate(MAX_QUERY_IDS);

    let endpoint = effective_signal_v2_endpoint(signal_server);
    let cache_key = format!("{endpoint}|{}", normalized.join(","));
    if let Some(cache) = ONLINE_QUERY_CACHE.get() {
        if let Ok(guard) = cache.lock() {
            if let Some((cached_online, cached_at, ttl)) = guard.get(&cache_key) {
                if cached_at.elapsed() < *ttl {
                    return Ok(cached_online.clone());
                }
            }
        }
    }

    let mut direct_targets = Vec::new();
    let mut signal_ids = Vec::new();
    for id in &normalized {
        if is_direct_ip_target(id) {
            direct_targets.push(id.clone());
        } else {
            signal_ids.push(id.clone());
        }
    }

    let direct_fut = async {
        let mut set = JoinSet::new();
        for target in direct_targets {
            set.spawn(async move {
                if probe_direct_ip_online(&target).await {
                    Some(target)
                } else {
                    None
                }
            });
        }
        let mut out = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(Some(t)) = res {
                out.push(t);
            }
        }
        out
    };

    let signal_fut = async {
        if signal_ids.is_empty() {
            return Ok::<Vec<String>, SignalError>(Vec::new());
        }
        let mut conn = timeout(V2_QUERY_TIMEOUT, V2Conn::connect_with_retry(&endpoint))
            .await
            .map_err(|_| SignalError::Timeout)??;
        conn.write_query_online(&signal_ids).await?;
        timeout(V2_QUERY_TIMEOUT, conn.read_online_result())
            .await
            .map_err(|_| SignalError::Timeout)?
    };

    let (direct_online, signal_res) = tokio::join!(direct_fut, signal_fut);
    let mut online = direct_online;
    match signal_res {
        Ok(sig_online) => {
            for id in sig_online {
                if !online.contains(&id) {
                    online.push(id);
                }
            }
        }
        Err(e) if online.is_empty() && !signal_ids.is_empty() => return Err(e),
        Err(_) => {}
    }

    let all_online = normalized.iter().all(|id| online.contains(id));
    let ttl = if all_online {
        ONLINE_QUERY_CACHE_TTL
    } else {
        ONLINE_QUERY_OFFLINE_CACHE_TTL
    };
    let cache = ONLINE_QUERY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 64 {
            guard.retain(|_, (_, ts, t)| ts.elapsed() < *t);
        }
        guard.insert(cache_key, (online.clone(), Instant::now(), ttl));
    }
    Ok(online)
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

    #[test]
    fn effective_endpoint_migrates_legacy_default_to_v2() {
        assert_eq!(effective_signal_v2_endpoint(""), DEFAULT_SIGNAL_V2_URL);
        assert_eq!(
            effective_signal_v2_endpoint(LEGACY_DEFAULT_SIGNAL_V2_URL),
            DEFAULT_SIGNAL_V2_URL
        );
        assert_eq!(
            effective_signal_v2_endpoint(&format!("{LEGACY_DEFAULT_SIGNAL_V2_URL}/")),
            DEFAULT_SIGNAL_V2_URL
        );
        assert_eq!(
            effective_signal_v2_endpoint("tcp://127.0.0.1:21126"),
            "tcp://127.0.0.1:21126"
        );
    }

    #[test]
    fn register_sig_payload_matches_desktop_1_0_0_spec() {
        let nonce = [0x11u8; 32];
        let pk = [0x22u8; 32];
        let id = "sdm-00112233:c:44556677";
        let p = build_register_sig_payload(id, &nonce, &pk);
        assert!(p.starts_with(b"SOLUNAR_SIG_V2_REG:"));
        let off = b"SOLUNAR_SIG_V2_REG:".len();
        assert_eq!(&p[off..off + 2], &(id.len() as u16).to_le_bytes());
        assert_eq!(&p[off + 2..off + 2 + id.len()], id.as_bytes());
        assert_eq!(&p[off + 2 + id.len()..off + 2 + id.len() + 32], &nonce);
        assert_eq!(&p[off + 2 + id.len() + 32..], &pk);
    }

    #[test]
    fn fips203_pqc_reply_verify_decrypt_and_tamper_rejection() {
        use fips203::ml_kem_768;
        use fips203::traits::{Encaps, SerDes};
        use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};

        let pqc_cli = PqcClientState::new().unwrap();
        let mut rng = rand::rngs::OsRng;
        let host_sign_sk = SigningKey::generate(&mut rng);
        let host_sign_pk = host_sign_sk.verifying_key().to_bytes();

        // Simulate SolunarDesk 1.0.0 host PqcServerHandshake::respond
        let cli_x: [u8; 32] = pqc_cli.client_hello[1..33].try_into().unwrap();
        let ek_arr: [u8; 1184] = pqc_cli.client_hello[33..].try_into().unwrap();
        let ek = ml_kem_768::EncapsKey::try_from_bytes(ek_arr).unwrap();
        let (ml_ss, ct) = ek.try_encaps().unwrap();
        let srv_x_sk = X25519StaticSecret::random_from_rng(rng);
        let srv_x_pk = X25519PublicKey::from(&srv_x_sk);
        let x_ss = srv_x_sk.diffie_hellman(&X25519PublicKey::from(cli_x));

        let mut server_hello = Vec::with_capacity(PQC_SERVER_HELLO_LEN);
        server_hello.push(SUITE_X25519_MLKEM768);
        server_hello.extend_from_slice(srv_x_pk.as_bytes());
        server_hello.extend_from_slice(&ct.into_bytes());

        let mut ikm = [0u8; 64];
        ikm[0..32].copy_from_slice(x_ss.as_bytes());
        ikm[32..64].copy_from_slice(&ml_ss.into_bytes());
        let srv_km =
            crate::slnp_transport::SessionKeys::derive(&ikm, &pqc_cli.client_hello, &server_hello)
                .unwrap();

        let eps = b"udp://192.168.1.20:51000,tcp://192.168.1.20:51001";
        let mut plain = Vec::new();
        plain.extend_from_slice(&V2_REPLY_PLAIN_MAGIC);
        plain.extend_from_slice(&0u16.to_le_bytes());
        plain.extend_from_slice(&(eps.len() as u16).to_le_bytes());
        plain.extend_from_slice(eps);

        let ciphertext = srv_km
            .cipher_for(Direction::ServerToClient)
            .seal(0, 2026, SUITE_X25519_MLKEM768, &plain)
            .unwrap();
        let transcript = build_agile_reply_sig_payload(
            SUITE_X25519_MLKEM768,
            "sdm-1:c:2",
            "host-pqc",
            2026,
            &pqc_cli.client_hello,
            &server_hello,
            &ciphertext,
        );
        let sig = host_sign_sk.sign(&transcript);

        let mut kem_blob = Vec::with_capacity(4 + server_hello.len() + 32 + 64);
        kem_blob.extend_from_slice(&REPLY_KEM_MAGIC);
        kem_blob.extend_from_slice(&server_hello);
        kem_blob.extend_from_slice(&host_sign_pk);
        kem_blob.extend_from_slice(&sig.to_bytes());

        let reply = SignalEnvelope {
            to_id: "sdm-1:c:2".to_string(),
            from_id: "host-pqc".to_string(),
            msg_id: 2027,
            ts_ms: 2027,
            ttl_ms: 5_000,
            suite_id: SUITE_X25519_MLKEM768,
            sig_alg: SIG_ALG_ED25519,
            kem_blob,
            ciphertext,
        };

        let (decoded, verified_pk) =
            open_pqc_host_reply("sdm-1:c:2", "host-pqc", 2026, &pqc_cli, &reply).unwrap();
        assert_eq!(verified_pk, host_sign_pk);
        assert_eq!(
            decoded.direct_endpoints,
            vec!["udp://192.168.1.20:51000", "tcp://192.168.1.20:51001"]
        );

        // Tampered ciphertext must be rejected
        let mut bad = reply.clone();
        let last = bad.ciphertext.len() - 1;
        bad.ciphertext[last] ^= 0x01;
        assert!(open_pqc_host_reply("sdm-1:c:2", "host-pqc", 2026, &pqc_cli, &bad).is_err());

        // Suite downgrade must be rejected
        let mut downgrade = reply.clone();
        downgrade.suite_id = SUITE_X25519;
        assert!(open_pqc_host_reply("sdm-1:c:2", "host-pqc", 2026, &pqc_cli, &downgrade).is_err());
    }

    #[test]
    fn register_access_mac_and_tofu_host_key_pinning() {
        let nonce = [0xAAu8; 32];
        let pk = [0xBBu8; 32];
        let mac1 = compute_register_access_mac("secret-key", "sdm-1:c:2", &nonce, &pk);
        let mac2 = compute_register_access_mac("secret-key", "sdm-1:c:2", &nonce, &pk);
        let mac3 = compute_register_access_mac("other-key", "sdm-1:c:2", &nonce, &pk);
        assert_eq!(mac1, mac2);
        assert_ne!(mac1, mac3);

        let peer = "tofu-test-peer-101";
        let pk_a = [0x12u8; 32];
        let pk_b = [0x34u8; 32];
        clear_pinned_host_key(peer);
        assert!(verify_or_pin_host_pk(peer, &pk_a).is_ok());
        assert!(verify_or_pin_host_pk("tofu-test-peer-101 ", &pk_a).is_ok());
        assert!(verify_or_pin_host_pk(peer, &pk_b).is_err());

        clear_pinned_host_key(peer);
        assert!(verify_or_pin_host_pk(peer, &pk_b).is_ok());
        clear_pinned_host_key(peer);
    }

    #[test]
    fn split_relay_errors_and_prioritize_wan_candidates() {
        let eps = vec![
            "udp://203.0.113.10:50000".to_string(),
            "relay_err:relay_auth_failed".to_string(),
            "tcp://192.168.1.50:21118".to_string(),
            "udp://198.51.100.20:50001".to_string(),
            "relay_err:relay_auth_failed".to_string(),
        ];
        let (direct, errs) = split_direct_and_relay_errors(&eps);
        assert_eq!(errs, vec!["relay_auth_failed"]);
        assert_eq!(direct.len(), 3);

        let peer = "wan-cache-test-peer-101";
        let stalled_ip: IpAddr = "203.0.113.10".parse().unwrap();
        let verified_ip: IpAddr = "198.51.100.20".parse().unwrap();
        record_stalled_direct_ips(peer, &[stalled_ip]);
        record_verified_direct_ip(peer, verified_ip);

        let ranked = prioritize_and_filter_wan_candidates(peer, direct.clone(), true);
        assert!(!ranked.iter().any(|e| e.contains("203.0.113.10")));
        assert!(ranked.iter().any(|e| e.contains("198.51.100.20")));
        assert!(ranked.iter().any(|e| e.contains("192.168.1.50")));
    }

    #[tokio::test]
    async fn query_online_peers_probes_direct_ip_and_caches() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let accept_task = tokio::spawn(async move {
            let _ = listener.accept().await;
        });

        let target = addr.to_string();
        let online = query_online_peers("", std::slice::from_ref(&target))
            .await
            .unwrap();
        assert_eq!(online, vec![target.clone()]);

        // Drop listener; cached result (20s TTL for all-online) must still return online immediately.
        accept_task.abort();
        let cached = query_online_peers("", std::slice::from_ref(&target))
            .await
            .unwrap();
        assert_eq!(cached, vec![target]);
    }

    #[tokio::test]
    async fn connect_byor_relay_v2_ws_pairing_and_duplex_echo() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = Vec::new();
            let mut b = [0u8; 1];
            loop {
                sock.read_exact(&mut b).await.unwrap();
                req_buf.push(b[0]);
                if req_buf.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let resp = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n";
            sock.write_all(resp).await.unwrap();

            // Read pairing frame (0x11)
            let (_fin, op, pair_data) = read_ws_frame(&mut sock, 4096).await.unwrap();
            assert_eq!(op, 0x2);
            assert_eq!(pair_data[0], RELAY_CLIENT_PAIR);

            // Send unmasked server WS binary frame with RELAY_OK (0x00)
            sock.write_all(&[0x82, 0x01, RELAY_OK]).await.unwrap();

            // Echo one framed payload back to client
            let (_fin2, op2, payload) = read_ws_frame(&mut sock, 4096).await.unwrap();
            assert_eq!(op2, 0x2);
            let mut out = vec![0x82, payload.len() as u8];
            out.extend_from_slice(&payload);
            sock.write_all(&out).await.unwrap();
        });

        let ticket = RelayTicket {
            endpoint: format!("ws://{addr}/relay"),
            expires_at_ms: now_ms() + 60_000,
            token: vec![0xDE, 0xAD, 0xBE, 0xEF],
        };
        let mut proto = connect_byor_relay_v2("178777368", &ticket).await.unwrap();
        proto.send_frame(b"hello-slnp-ws").await.unwrap();
        let echo = proto.recv_frame().await.unwrap();
        assert_eq!(echo, b"hello-slnp-ws");
        server.await.unwrap();
    }
}
