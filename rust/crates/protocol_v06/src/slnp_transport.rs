//! Clean-room MPL-2.0 SLNP v2.0 (`solunar-pulse`) client data plane over punched UDP.
//!
//! Interoperates natively with `SolunarDesk-1.0.0` hosts running `BUILTIN_PULSE` (`b"SLNP"`):
//! - NIST FIPS 203 hybrid PQC handshake (`X25519 + ML-KEM-768`) + HKDF-SHA256 key schedule
//!   with automatic fallback to legacy pre-PQC SLNP servers.
//! - Single-pass stateless explicit-nonce AES-256-GCM (`DATA_FLAG_EXPLICIT_NONCE`) on
//!   `LANE_PRIMARY` and PSK-bound `LANE_INPUT` (priority 0, zero head-of-line blocking).
//! - 0-RTT GF(256) Cauchy RLNC FEC decoder (`PKT_FEC`) for Wi-Fi / 5G burst loss recovery.
//! - 256-bit and 1024-bit extended SACK (`PKT_ACK` + live `rx_kbps` feedback for host BBRv3)
//!   and surgical 4ms NACK (`PKT_NACK`) recovery.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use fips203::ml_kem_768;
use fips203::traits::{Decaps, KeyGen, SerDes};
use hkdf::Hkdf;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret as X25519StaticSecret};

use crate::framing::{encode_frame_header, ProtocolStream, ProtocolWriter};

pub const SLNP_MAGIC: [u8; 4] = *b"SLNP";
pub const SLNP_VERSION: u8 = 1;
pub const SLNP_HEADER_LEN: usize = 24;
pub const SLNP_MAX_PAYLOAD: usize = 1320;

pub const LANE_PRIMARY: u8 = 0;
pub const LANE_INPUT: u8 = 1;

pub const PKT_HELLO: u8 = 0x01;
pub const PKT_HELLO_ACK: u8 = 0x02;
pub const PKT_DATA: u8 = 0x10;
pub const PKT_FEC: u8 = 0x11;
pub const PKT_ACK: u8 = 0x20;
pub const PKT_NACK: u8 = 0x21;
pub const PKT_PING: u8 = 0x30;
pub const PKT_PONG: u8 = 0x31;
pub const PKT_LANE_OPEN: u8 = 0x40;
pub const PKT_LANE_OPEN_ACK: u8 = 0x41;
pub const PKT_PATH_CHALLENGE: u8 = 0x50;
pub const PKT_PATH_RESPONSE: u8 = 0x51;

pub const HELLO_FLAG_EXT_SACK: u8 = 1 << 0;
pub const HELLO_FLAG_PQC_HYBRID: u8 = 1 << 4;
/// Mobile viewer advertises 1024-bit extended SACK and NIST FIPS 203 PQC hybrid.
/// Deliberately omits `HELLO_FLAG_PHASE_FEEDBACK` (no Android Choreographer VSync loop).
const MOBILE_HELLO_FLAGS: u8 = HELLO_FLAG_EXT_SACK | HELLO_FLAG_PQC_HYBRID;

pub const ACK_FLAG_EXT_SACK: u8 = 1 << 0;
pub const DATA_FLAG_EXPLICIT_NONCE: u8 = 1 << 2;

pub(crate) const SUITE_X25519_MLKEM768: u8 = 0x02;
const X25519_PK_LEN: usize = 32;
const MLKEM768_EK_LEN: usize = 1184;
const MLKEM768_CT_LEN: usize = 1088;
pub(crate) const PQC_CLIENT_HELLO_LEN: usize = 1 + X25519_PK_LEN + MLKEM768_EK_LEN;
pub(crate) const PQC_SERVER_HELLO_LEN: usize = 1 + X25519_PK_LEN + MLKEM768_CT_LEN;
const TRANSCRIPT_DOMAIN: &[u8] = b"SLNP-v2-PQC-HANDSHAKE";
const HKDF_INFO_KEYS: &[u8] = b"SLNP-v2-X25519-MLKEM768|epoch-0|keys";

const PATH_CHALLENGE_MIN_LEN: usize = 20;
const MAX_BRIDGE_FRAME_LEN: usize = 32 * 1024 * 1024;

// ---------------------------------------------------------------------------
// WAN RFC 6347 DTLS 1.2 Carrier Framing (Clean-Room Interop with Desktop 1.0.1)
// ---------------------------------------------------------------------------

pub(crate) mod dtls_carrier {
    use super::{IpAddr, SocketAddr, PKT_HELLO, PKT_HELLO_ACK, SLNP_HEADER_LEN, SLNP_MAGIC};

    pub const DTLS_CONTENT_HANDSHAKE: u8 = 0x16;
    pub const DTLS_CONTENT_APP_DATA: u8 = 0x17;
    pub const DTLS_VERSION_1_2: [u8; 2] = [0xfe, 0xfd];
    pub const DTLS_RECORD_HEADER_LEN: usize = 13;
    pub const DTLS_HANDSHAKE_HEADER_LEN: usize = 12;
    pub const DTLS_HANDSHAKE_FRAG_MAX: usize = 600;
    pub const DTLS_MAX_HANDSHAKE_LEN: usize = 2048;

    /// Returns true when `peer` is a public WAN address (activating RFC 6347 DTLS 1.2
    /// carrier framing). LAN and loopback peers stay raw `SLNP` with zero overhead.
    pub fn is_wan_peer(peer: SocketAddr) -> bool {
        match peer.ip() {
            IpAddr::V4(v4) => is_public_v4(v4),
            IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    is_public_v4(v4)
                } else {
                    let seg0 = v6.segments()[0];
                    !v6.is_loopback()
                        && !v6.is_unspecified()
                        && !v6.is_multicast()
                        && (seg0 & 0xfe00) != 0xfc00
                        && (seg0 & 0xffc0) != 0xfe80
                }
            }
        }
    }

    fn is_public_v4(v4: std::net::Ipv4Addr) -> bool {
        !v4.is_private()
            && !v4.is_loopback()
            && !v4.is_link_local()
            && !v4.is_unspecified()
            && !v4.is_broadcast()
            && !v4.is_multicast()
    }

    pub struct DtlsCarrierTx {
        enabled: bool,
        hs_record_seq: u64,
        app_record_seq: u64,
        hs_msg_seq: u16,
    }

    impl DtlsCarrierTx {
        pub fn new(enabled: bool) -> Self {
            Self {
                enabled,
                hs_record_seq: 0,
                app_record_seq: 0,
                hs_msg_seq: 0,
            }
        }

        pub fn wrap_into(&mut self, pkt: &[u8], out: &mut Vec<Vec<u8>>) {
            out.clear();
            if !self.enabled {
                out.push(pkt.to_vec());
                return;
            }

            if pkt.len() >= SLNP_HEADER_LEN
                && pkt[0..4] == SLNP_MAGIC
                && (pkt[5] == PKT_HELLO || pkt[5] == PKT_HELLO_ACK)
                && pkt.len() <= DTLS_MAX_HANDSHAKE_LEN
            {
                let msg_type = if pkt[5] == PKT_HELLO { 0x01u8 } else { 0x02u8 };
                let msg_seq = self.hs_msg_seq;
                self.hs_msg_seq = self.hs_msg_seq.wrapping_add(1);
                let total_len = pkt.len();
                let mut offset = 0usize;
                while offset < total_len {
                    let frag_len = (total_len - offset).min(DTLS_HANDSHAKE_FRAG_MAX);
                    let rec_len = DTLS_HANDSHAKE_HEADER_LEN + frag_len;
                    let seq = self.hs_record_seq;
                    self.hs_record_seq = (self.hs_record_seq + 1) & 0x0000_FFFF_FFFF_FFFF;

                    let mut rec = Vec::with_capacity(DTLS_RECORD_HEADER_LEN + rec_len);
                    rec.push(DTLS_CONTENT_HANDSHAKE);
                    rec.extend_from_slice(&DTLS_VERSION_1_2);
                    rec.extend_from_slice(&0u16.to_be_bytes());
                    rec.extend_from_slice(&seq.to_be_bytes()[2..8]);
                    rec.extend_from_slice(&(rec_len as u16).to_be_bytes());

                    rec.push(msg_type);
                    rec.extend_from_slice(&(total_len as u32).to_be_bytes()[1..4]);
                    rec.extend_from_slice(&msg_seq.to_be_bytes());
                    rec.extend_from_slice(&(offset as u32).to_be_bytes()[1..4]);
                    rec.extend_from_slice(&(frag_len as u32).to_be_bytes()[1..4]);
                    rec.extend_from_slice(&pkt[offset..offset + frag_len]);
                    out.push(rec);
                    offset += frag_len;
                }
            } else if pkt.len() <= u16::MAX as usize {
                let seq = self.app_record_seq;
                self.app_record_seq = (self.app_record_seq + 1) & 0x0000_FFFF_FFFF_FFFF;
                let mut rec = Vec::with_capacity(DTLS_RECORD_HEADER_LEN + pkt.len());
                rec.push(DTLS_CONTENT_APP_DATA);
                rec.extend_from_slice(&DTLS_VERSION_1_2);
                rec.extend_from_slice(&1u16.to_be_bytes());
                rec.extend_from_slice(&seq.to_be_bytes()[2..8]);
                rec.extend_from_slice(&(pkt.len() as u16).to_be_bytes());
                rec.extend_from_slice(pkt);
                out.push(rec);
            } else {
                out.push(pkt.to_vec());
            }
        }
    }

    pub struct DtlsCarrierRx {
        hs_initialized: bool,
        hs_msg_seq: u16,
        hs_total_len: usize,
        hs_received_count: usize,
        hs_completed: bool,
        hs_buf: [u8; DTLS_MAX_HANDSHAKE_LEN],
        hs_mask: [u64; DTLS_MAX_HANDSHAKE_LEN / 64],
    }

    impl DtlsCarrierRx {
        pub fn new() -> Self {
            Self {
                hs_initialized: false,
                hs_msg_seq: 0,
                hs_total_len: 0,
                hs_received_count: 0,
                hs_completed: false,
                hs_buf: [0u8; DTLS_MAX_HANDSHAKE_LEN],
                hs_mask: [0u64; DTLS_MAX_HANDSHAKE_LEN / 64],
            }
        }

        pub fn unwrap<'a>(&'a mut self, pkt: &'a [u8]) -> Option<&'a [u8]> {
            if pkt.len() >= 4 && pkt[0..4] == SLNP_MAGIC {
                return Some(pkt);
            }
            if pkt.len() < DTLS_RECORD_HEADER_LEN || pkt[1..3] != DTLS_VERSION_1_2 {
                return Some(pkt);
            }
            let rec_len = u16::from_be_bytes([pkt[11], pkt[12]]) as usize;
            if rec_len != pkt.len() - DTLS_RECORD_HEADER_LEN {
                return None;
            }
            let body = &pkt[DTLS_RECORD_HEADER_LEN..];
            match pkt[0] {
                DTLS_CONTENT_APP_DATA => Some(body),
                DTLS_CONTENT_HANDSHAKE => {
                    if body.len() < DTLS_HANDSHAKE_HEADER_LEN {
                        return None;
                    }
                    let total_len =
                        ((body[1] as usize) << 16) | ((body[2] as usize) << 8) | (body[3] as usize);
                    let msg_seq = u16::from_be_bytes([body[4], body[5]]);
                    let frag_offset =
                        ((body[6] as usize) << 16) | ((body[7] as usize) << 8) | (body[8] as usize);
                    let frag_len =
                        ((body[9] as usize) << 16) | ((body[10] as usize) << 8) | (body[11] as usize);
                    if total_len == 0
                        || total_len > DTLS_MAX_HANDSHAKE_LEN
                        || frag_len == 0
                        || frag_offset.saturating_add(frag_len) > total_len
                        || body.len() != DTLS_HANDSHAKE_HEADER_LEN + frag_len
                    {
                        return None;
                    }
                    if !self.hs_initialized || msg_seq != self.hs_msg_seq {
                        if self.hs_initialized && msg_seq.wrapping_sub(self.hs_msg_seq) >= 0x8000 {
                            return None;
                        }
                        self.hs_initialized = true;
                        self.hs_msg_seq = msg_seq;
                        self.hs_total_len = total_len;
                        self.hs_received_count = 0;
                        self.hs_completed = false;
                        self.hs_mask.fill(0);
                    } else if self.hs_completed || self.hs_total_len != total_len {
                        return None;
                    }
                    let frag = &body[DTLS_HANDSHAKE_HEADER_LEN..];
                    self.hs_buf[frag_offset..frag_offset + frag_len].copy_from_slice(frag);
                    for idx in frag_offset..frag_offset + frag_len {
                        let w = idx / 64;
                        let bit = 1u64 << (idx % 64);
                        if (self.hs_mask[w] & bit) == 0 {
                            self.hs_mask[w] |= bit;
                            self.hs_received_count += 1;
                        }
                    }
                    if self.hs_received_count == self.hs_total_len {
                        self.hs_completed = true;
                        Some(&self.hs_buf[..self.hs_total_len])
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
    }
}

/// Wrapper around the SLNP UDP socket that keeps WAN sockets unconnected during
/// `PKT_HELLO`/`PKT_HELLO_ACK` so peer-reflexive multi-egress NAT replies are
/// accepted and migrated before calling `connect(active_peer)`.
struct SlnpUdpLink {
    sock: Arc<UdpSocket>,
    active_peer: SocketAddr,
    connected: bool,
    carrier_tx: dtls_carrier::DtlsCarrierTx,
    scratch: Vec<Vec<u8>>,
}

impl SlnpUdpLink {
    fn new(sock: Arc<UdpSocket>, peer: SocketAddr, wan_mode: bool) -> Self {
        Self {
            sock,
            active_peer: peer,
            connected: !wan_mode,
            carrier_tx: dtls_carrier::DtlsCarrierTx::new(wan_mode),
            scratch: Vec::with_capacity(4),
        }
    }

    async fn send(&mut self, wire: &[u8]) {
        self.carrier_tx.wrap_into(wire, &mut self.scratch);
        for pkt in self.scratch.iter() {
            if self.connected {
                let _ = self.sock.send(pkt).await;
            } else {
                let _ = self.sock.send_to(pkt, self.active_peer).await;
            }
        }
    }

    async fn recv(&self, buf: &mut [u8]) -> io::Result<(usize, Option<SocketAddr>)> {
        if self.connected {
            let n = self.sock.recv(buf).await?;
            Ok((n, None))
        } else {
            let (n, from) = self.sock.recv_from(buf).await?;
            Ok((n, Some(crate::stun_punch::normalize_socket_addr(from))))
        }
    }

    fn migrate_peer(&mut self, new_peer: SocketAddr) {
        if !self.connected && new_peer != self.active_peer {
            self.active_peer = new_peer;
        }
    }

    async fn lock_connected(&mut self) {
        if !self.connected {
            if self.sock.connect(self.active_peer).await.is_ok() {
                self.connected = true;
            }
        }
    }
}

fn build_hello_wire(pqc: &Option<PqcClientState>, ts_us: u32) -> Vec<u8> {
    let (flags, payload) = match pqc.as_ref() {
        Some(st) => (MOBILE_HELLO_FLAGS, st.client_hello.as_slice()),
        None => (MOBILE_HELLO_FLAGS & !HELLO_FLAG_PQC_HYBRID, &[][..]),
    };
    let hdr = SlnpHeader {
        pkt_type: PKT_HELLO,
        lane_id: LANE_PRIMARY,
        flags,
        seq: 0,
        msg_id: 0,
        frag_idx: 0,
        frag_cnt: 0,
        ts_us,
    };
    hdr.encode_with_payload(payload)
}

// ---------------------------------------------------------------------------
// Wire Header & SACK Codec
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlnpHeader {
    pub pkt_type: u8,
    pub lane_id: u8,
    pub flags: u8,
    pub seq: u32,
    pub msg_id: u32,
    pub frag_idx: u16,
    pub frag_cnt: u16,
    pub ts_us: u32,
}

impl SlnpHeader {
    pub fn encode_with_payload(&self, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(SLNP_HEADER_LEN + payload.len());
        out.extend_from_slice(&SLNP_MAGIC);
        out.push(SLNP_VERSION);
        out.push(self.pkt_type);
        out.push(self.lane_id);
        out.push(self.flags);
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.msg_id.to_le_bytes());
        out.extend_from_slice(&self.frag_idx.to_le_bytes());
        out.extend_from_slice(&self.frag_cnt.to_le_bytes());
        out.extend_from_slice(&self.ts_us.to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    pub fn decode(raw: &[u8]) -> Option<(Self, &[u8])> {
        if raw.len() < SLNP_HEADER_LEN || raw[0..4] != SLNP_MAGIC || raw[4] != SLNP_VERSION {
            return None;
        }
        let hdr = Self {
            pkt_type: raw[5],
            lane_id: raw[6],
            flags: raw[7],
            seq: u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
            msg_id: u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]),
            frag_idx: u16::from_le_bytes([raw[16], raw[17]]),
            frag_cnt: u16::from_le_bytes([raw[18], raw[19]]),
            ts_us: u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]),
        };
        Some((hdr, &raw[SLNP_HEADER_LEN..]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SackPayload {
    pub ack_seq: u32,
    pub sack_mask: [u64; 16],
    pub echo_ts_us: u32,
    pub rx_kbps: u32,
}

impl SackPayload {
    pub fn encode_legacy(&self) -> [u8; 44] {
        let mut out = [0u8; 44];
        out[0..4].copy_from_slice(&self.ack_seq.to_le_bytes());
        for i in 0..4 {
            let off = 4 + i * 8;
            out[off..off + 8].copy_from_slice(&self.sack_mask[i].to_le_bytes());
        }
        out[36..40].copy_from_slice(&self.echo_ts_us.to_le_bytes());
        out[40..44].copy_from_slice(&self.rx_kbps.to_le_bytes());
        out
    }

    pub fn encode_ext(&self) -> [u8; 140] {
        let mut out = [0u8; 140];
        out[0..4].copy_from_slice(&self.ack_seq.to_le_bytes());
        for i in 0..16 {
            let off = 4 + i * 8;
            out[off..off + 8].copy_from_slice(&self.sack_mask[i].to_le_bytes());
        }
        out[132..136].copy_from_slice(&self.echo_ts_us.to_le_bytes());
        out[136..140].copy_from_slice(&self.rx_kbps.to_le_bytes());
        out
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        if raw.len() >= 140 {
            let ack_seq = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
            let mut mask = [0u64; 16];
            for i in 0..16 {
                let off = 4 + i * 8;
                mask[i] = u64::from_le_bytes(raw[off..off + 8].try_into().ok()?);
            }
            let echo_ts_us = u32::from_le_bytes([raw[132], raw[133], raw[134], raw[135]]);
            let rx_kbps = u32::from_le_bytes([raw[136], raw[137], raw[138], raw[139]]);
            Some(Self {
                ack_seq,
                sack_mask: mask,
                echo_ts_us,
                rx_kbps,
            })
        } else if raw.len() >= 44 {
            let ack_seq = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
            let mut mask = [0u64; 16];
            for i in 0..4 {
                let off = 4 + i * 8;
                mask[i] = u64::from_le_bytes(raw[off..off + 8].try_into().ok()?);
            }
            let echo_ts_us = u32::from_le_bytes([raw[36], raw[37], raw[38], raw[39]]);
            let rx_kbps = u32::from_le_bytes([raw[40], raw[41], raw[42], raw[43]]);
            Some(Self {
                ack_seq,
                sack_mask: mask,
                echo_ts_us,
                rx_kbps,
            })
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// NIST FIPS 203 (X25519 + ML-KEM-768) Hybrid PQC & Stateless AES-256-GCM
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    ClientToServer = 0,
    ServerToClient = 1,
}

#[derive(Clone)]
pub(crate) struct SessionKeys {
    pub(crate) c2s_key: [u8; 32],
    pub(crate) c2s_salt: [u8; 4],
    pub(crate) s2c_key: [u8; 32],
    pub(crate) s2c_salt: [u8; 4],
    transcript_hash: [u8; 32],
}

impl SessionKeys {
    pub(crate) fn derive(ikm: &[u8], client_hello: &[u8], server_hello: &[u8]) -> Result<Self, ()> {
        let mut h = Sha256::new();
        h.update(TRANSCRIPT_DOMAIN);
        h.update((client_hello.len() as u32).to_le_bytes());
        h.update(client_hello);
        h.update((server_hello.len() as u32).to_le_bytes());
        h.update(server_hello);
        let transcript_hash: [u8; 32] = h.finalize().into();

        let hk = Hkdf::<Sha256>::new(Some(&transcript_hash), ikm);
        let mut okm = [0u8; 72];
        hk.expand(HKDF_INFO_KEYS, &mut okm).map_err(|_| ())?;

        let mut c2s_key = [0u8; 32];
        let mut c2s_salt = [0u8; 4];
        let mut s2c_key = [0u8; 32];
        let mut s2c_salt = [0u8; 4];
        c2s_key.copy_from_slice(&okm[0..32]);
        c2s_salt.copy_from_slice(&okm[32..36]);
        s2c_key.copy_from_slice(&okm[36..68]);
        s2c_salt.copy_from_slice(&okm[68..72]);

        Ok(Self {
            c2s_key,
            c2s_salt,
            s2c_key,
            s2c_salt,
            transcript_hash,
        })
    }

    /// Matches `solunar-pulse::crypto::SessionKeyMaterial::mix_lane_psk` byte-for-byte.
    pub(crate) fn mix_lane_psk(&self, lane_id: u8, psk: &[u8; 32]) -> Self {
        let mut salt_hasher = Sha256::new();
        salt_hasher.update(b"SLNP-v2-lane-psk");
        salt_hasher.update(b"SLNP-v2-X25519-MLKEM768");
        salt_hasher.update([0u8, lane_id]); // [epoch=0, lane_id]
        salt_hasher.update(psk);
        let salt = salt_hasher.finalize();

        let mut ikm = [0u8; 96];
        ikm[0..32].copy_from_slice(&self.c2s_key);
        ikm[32..64].copy_from_slice(&self.s2c_key);
        ikm[64..96].copy_from_slice(psk);

        let hk = Hkdf::<Sha256>::new(Some(&salt), &ikm);
        let mut info = [0u8; 15];
        info[..13].copy_from_slice(b"SLNP-v2-lane|");
        info[13] = lane_id;
        info[14] = 0; // key epoch 0
        let mut okm = [0u8; 72];
        let _ = hk.expand(&info, &mut okm);

        let mut c2s_key = [0u8; 32];
        let mut c2s_salt = [0u8; 4];
        let mut s2c_key = [0u8; 32];
        let mut s2c_salt = [0u8; 4];
        c2s_key.copy_from_slice(&okm[0..32]);
        c2s_salt.copy_from_slice(&okm[32..36]);
        s2c_key.copy_from_slice(&okm[36..68]);
        s2c_salt.copy_from_slice(&okm[68..72]);

        Self {
            c2s_key,
            c2s_salt,
            s2c_key,
            s2c_salt,
            transcript_hash: self.transcript_hash,
        }
    }

    pub(crate) fn cipher_for(&self, dir: Direction) -> ExplicitNonceCipher {
        match dir {
            Direction::ClientToServer => ExplicitNonceCipher::new(&self.c2s_key, self.c2s_salt, 0),
            Direction::ServerToClient => ExplicitNonceCipher::new(&self.s2c_key, self.s2c_salt, 1),
        }
    }
}

pub(crate) struct ExplicitNonceCipher {
    aead: Aes256Gcm,
    salt: [u8; 4],
    dir_bit: u8,
}

impl ExplicitNonceCipher {
    fn new(key: &[u8; 32], salt: [u8; 4], dir_bit: u8) -> Self {
        Self {
            aead: Aes256Gcm::new_from_slice(key).expect("32-byte AES-256 key"),
            salt,
            dir_bit: dir_bit & 1,
        }
    }

    fn build_nonce_and_aad(&self, lane: u8, msg_id: u64, flags: u8) -> ([u8; 12], [u8; 10]) {
        let dir_lane = (self.dir_bit << 7) | (lane & 0x7F);
        let id_be = msg_id.to_be_bytes();
        let mut nonce = [0u8; 12];
        nonce[0..4].copy_from_slice(&self.salt);
        nonce[4] = dir_lane;
        nonce[5] = 0; // key epoch 0
        nonce[6..12].copy_from_slice(&id_be[2..8]);

        let mut aad = [0u8; 10];
        aad[0] = dir_lane;
        aad[1] = 0;
        aad[2] = flags;
        aad[3] = 0;
        aad[4..10].copy_from_slice(&id_be[2..8]);
        (nonce, aad)
    }

    pub(crate) fn seal(&self, lane: u8, msg_id: u64, flags: u8, plain: &[u8]) -> Result<Vec<u8>, ()> {
        let (nonce, aad) = self.build_nonce_and_aad(lane, msg_id, flags);
        self.aead
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plain,
                    aad: &aad,
                },
            )
            .map_err(|_| ())
    }

    pub(crate) fn open(&self, lane: u8, msg_id: u64, flags: u8, ct: &[u8]) -> Result<Vec<u8>, ()> {
        let (nonce, aad) = self.build_nonce_and_aad(lane, msg_id, flags);
        self.aead
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: ct,
                    aad: &aad,
                },
            )
            .map_err(|_| ())
    }
}

struct LegacyInputCipher {
    aead: Aes256Gcm,
    tx_dir: u8,
    rx_dir: u8,
    tx_nonce: u64,
    rx_nonce: u64,
}

impl LegacyInputCipher {
    fn new(key: [u8; 32], dial: bool) -> Self {
        Self {
            aead: Aes256Gcm::new_from_slice(&key).expect("32-byte AES-256 key"),
            tx_dir: if dial { 1 } else { 2 },
            rx_dir: if dial { 2 } else { 1 },
            tx_nonce: 0,
            rx_nonce: 0,
        }
    }

    fn seal(&mut self, plain: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0u8; 12];
        nonce[0] = self.tx_dir;
        nonce[4..12].copy_from_slice(&self.tx_nonce.to_le_bytes());
        self.tx_nonce = self.tx_nonce.wrapping_add(1);
        self.aead.encrypt(Nonce::from_slice(&nonce), plain).ok()
    }

    fn open(&mut self, ct: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0u8; 12];
        nonce[0] = self.rx_dir;
        nonce[4..12].copy_from_slice(&self.rx_nonce.to_le_bytes());
        self.rx_nonce = self.rx_nonce.wrapping_add(1);
        self.aead.decrypt(Nonce::from_slice(&nonce), ct).ok()
    }
}

enum InputLaneCipher {
    Legacy(LegacyInputCipher),
    Pqc {
        tx: ExplicitNonceCipher,
        rx: ExplicitNonceCipher,
    },
}

impl InputLaneCipher {
    fn seal(&mut self, msg_id: u64, plain: &[u8]) -> Option<(u8, Vec<u8>)> {
        match self {
            Self::Legacy(c) => c.seal(plain).map(|ct| (0, ct)),
            Self::Pqc { tx, .. } => tx
                .seal(LANE_INPUT, msg_id, DATA_FLAG_EXPLICIT_NONCE, plain)
                .ok()
                .map(|ct| (DATA_FLAG_EXPLICIT_NONCE, ct)),
        }
    }

    #[allow(dead_code)]
    fn open(&mut self, msg_id: u64, flags: u8, ct: &[u8]) -> Option<Vec<u8>> {
        match self {
            Self::Legacy(c) => c.open(ct),
            Self::Pqc { rx, .. } => {
                if (flags & DATA_FLAG_EXPLICIT_NONCE) == 0 {
                    return None;
                }
                rx.open(LANE_INPUT, msg_id, flags, ct).ok()
            }
        }
    }
}

pub(crate) struct PqcClientState {
    x25519_sk: X25519StaticSecret,
    mlkem_dk: ml_kem_768::DecapsKey,
    pub(crate) client_hello: Vec<u8>,
}

impl PqcClientState {
    pub(crate) fn new() -> Result<Self, ()> {
        let x25519_sk = X25519StaticSecret::random_from_rng(OsRng);
        let x25519_pk = X25519PublicKey::from(&x25519_sk);
        let (ek, dk) = ml_kem_768::KG::try_keygen().map_err(|_| ())?;
        let ek_bytes = ek.into_bytes();

        let mut hello = Vec::with_capacity(PQC_CLIENT_HELLO_LEN);
        hello.push(SUITE_X25519_MLKEM768);
        hello.extend_from_slice(x25519_pk.as_bytes());
        hello.extend_from_slice(&ek_bytes);

        Ok(Self {
            x25519_sk,
            mlkem_dk: dk,
            client_hello: hello,
        })
    }

    pub(crate) fn finish(&self, server_hello: &[u8]) -> Result<SessionKeys, ()> {
        if server_hello.len() != PQC_SERVER_HELLO_LEN || server_hello[0] != SUITE_X25519_MLKEM768 {
            return Err(());
        }
        let srv_x25519: [u8; X25519_PK_LEN] =
            server_hello[1..1 + X25519_PK_LEN].try_into().map_err(|_| ())?;
        let ct_arr: [u8; MLKEM768_CT_LEN] = server_hello[1 + X25519_PK_LEN..]
            .try_into()
            .map_err(|_| ())?;

        let x_ss = self.x25519_sk.diffie_hellman(&X25519PublicKey::from(srv_x25519));
        if !x_ss.was_contributory() {
            return Err(());
        }
        let ct = ml_kem_768::CipherText::try_from_bytes(ct_arr).map_err(|_| ())?;
        let ml_ss = self.mlkem_dk.try_decaps(&ct).map_err(|_| ())?;

        let mut ikm = [0u8; 64];
        ikm[0..32].copy_from_slice(x_ss.as_bytes());
        ikm[32..64].copy_from_slice(&ml_ss.into_bytes());
        SessionKeys::derive(&ikm, &self.client_hello, server_hello)
    }
}

// ---------------------------------------------------------------------------
// Clean-Room GF(256) (poly 0x11D) Cauchy RLNC FEC Decoder (0-RTT Recovery)
// ---------------------------------------------------------------------------

struct Gf256 {
    exp: [u8; 512],
    log: [u8; 256],
}

fn gf() -> &'static Gf256 {
    static T: OnceLock<Gf256> = OnceLock::new();
    T.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut v: u16 = 1;
        for i in 0..255usize {
            exp[i] = v as u8;
            exp[i + 255] = v as u8;
            log[v as usize] = i as u8;
            v <<= 1;
            if (v & 0x100) != 0 {
                v ^= 0x11D;
            }
        }
        exp[510] = exp[0];
        exp[511] = exp[1];
        Gf256 { exp, log }
    })
}

#[inline]
fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let t = gf();
    t.exp[t.log[a as usize] as usize + t.log[b as usize] as usize]
}

#[inline]
fn gf_inv(a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    let t = gf();
    t.exp[255 - t.log[a as usize] as usize]
}

#[inline]
fn cauchy(parity_idx: u8, src_idx: u8) -> u8 {
    gf_inv(parity_idx ^ 32u8.wrapping_add(src_idx))
}

fn gf_mul_acc(dst: &mut [u8], src: &[u8], coeff: u8) {
    if coeff == 0 {
        return;
    }
    let n = dst.len().min(src.len());
    if coeff == 1 {
        for i in 0..n {
            dst[i] ^= src[i];
        }
        return;
    }
    let t = gf();
    let lc = t.log[coeff as usize] as usize;
    for i in 0..n {
        let s = src[i];
        if s != 0 {
            dst[i] ^= t.exp[t.log[s as usize] as usize + lc];
        }
    }
}

fn gf_scale(dst: &mut [u8], coeff: u8) {
    if coeff == 1 {
        return;
    }
    if coeff == 0 {
        dst.fill(0);
        return;
    }
    let t = gf();
    let lc = t.log[coeff as usize] as usize;
    for b in dst.iter_mut() {
        let v = *b;
        if v != 0 {
            *b = t.exp[t.log[v as usize] as usize + lc];
        }
    }
}

struct FecParity {
    base_seq: u32,
    group_len: u8,
    parity_idx: u8,
    coded: Vec<u8>,
}

impl FecParity {
    fn decode(raw: &[u8]) -> Option<Self> {
        if raw.len() < 10 {
            return None;
        }
        let base_seq = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        let group_len = raw[4];
        let parity_idx = raw[5];
        if group_len < 2 || group_len > 32 {
            return None;
        }
        Some(Self {
            base_seq,
            group_len,
            parity_idx,
            coded: raw[8..].to_vec(),
        })
    }
}

struct FecGroup {
    group_len: usize,
    sources: Vec<Option<Vec<u8>>>,
    parities: Vec<(u8, Vec<u8>)>,
    solved: bool,
}

struct RlncRxDecoder {
    recent: BTreeMap<u32, Vec<u8>>,
    groups: BTreeMap<u32, FecGroup>,
}

impl RlncRxDecoder {
    fn new() -> Self {
        Self {
            recent: BTreeMap::new(),
            groups: BTreeMap::new(),
        }
    }

    fn frame_pkt(pkt: &[u8]) -> Vec<u8> {
        let mut f = Vec::with_capacity(2 + pkt.len());
        f.extend_from_slice(&(pkt.len() as u16).to_le_bytes());
        f.extend_from_slice(pkt);
        f
    }

    fn unframe(buf: &[u8]) -> Option<Vec<u8>> {
        if buf.len() < 2 {
            return None;
        }
        let len = u16::from_le_bytes([buf[0], buf[1]]) as usize;
        if 2 + len > buf.len() {
            return None;
        }
        Some(buf[2..2 + len].to_vec())
    }

    fn on_source(&mut self, seq: u32, pkt: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let framed = Self::frame_pkt(pkt);
        self.recent.insert(seq, framed.clone());
        while self.recent.len() > 256 {
            if let Some(&k) = self.recent.keys().next() {
                self.recent.remove(&k);
            }
        }
        let bases: Vec<u32> = self
            .groups
            .iter()
            .filter(|(&b, g)| !g.solved && seq.wrapping_sub(b) < g.group_len as u32)
            .map(|(&b, _)| b)
            .collect();
        let mut out = Vec::new();
        for base in bases {
            if let Some(g) = self.groups.get_mut(&base) {
                let idx = seq.wrapping_sub(base) as usize;
                if idx < g.group_len && g.sources[idx].is_none() {
                    g.sources[idx] = Some(framed.clone());
                    out.extend(Self::solve(base, g));
                }
            }
        }
        for (r_seq, r_pkt) in &out {
            self.recent.insert(*r_seq, Self::frame_pkt(r_pkt));
        }
        out
    }

    fn on_parity(&mut self, p: FecParity) -> Vec<(u32, Vec<u8>)> {
        let base = p.base_seq;
        let k = p.group_len as usize;
        let g = self.groups.entry(base).or_insert_with(|| {
            let mut sources = vec![None; k];
            for i in 0..k {
                let s = base.wrapping_add(i as u32);
                if let Some(buf) = self.recent.get(&s) {
                    sources[i] = Some(buf.clone());
                }
            }
            FecGroup {
                group_len: k,
                sources,
                parities: Vec::new(),
                solved: false,
            }
        });
        if g.solved {
            return Vec::new();
        }
        if !g.parities.iter().any(|(idx, _)| *idx == p.parity_idx) {
            g.parities.push((p.parity_idx, p.coded));
        }
        let out = Self::solve(base, g);
        for (r_seq, r_pkt) in &out {
            self.recent.insert(*r_seq, Self::frame_pkt(r_pkt));
        }
        while self.groups.len() > 64 {
            if let Some(&k) = self.groups.keys().next() {
                self.groups.remove(&k);
            }
        }
        out
    }

    fn solve(base: u32, g: &mut FecGroup) -> Vec<(u32, Vec<u8>)> {
        let missing: Vec<usize> = g
            .sources
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.is_none().then_some(i))
            .collect();
        if missing.is_empty() {
            g.solved = true;
            return Vec::new();
        }
        if missing.len() > g.parities.len() || missing.len() > 2 {
            return Vec::new();
        }
        let mut out = Vec::new();
        if missing.len() == 1 {
            let m0 = missing[0];
            let (p_idx, ref p_data) = g.parities[0];
            let mut rhs = p_data.clone();
            for (i, src) in g.sources.iter().enumerate() {
                if let Some(buf) = src {
                    gf_mul_acc(&mut rhs, buf, cauchy(p_idx, i as u8));
                }
            }
            gf_scale(&mut rhs, gf_inv(cauchy(p_idx, m0 as u8)));
            if let Some(pkt) = Self::unframe(&rhs) {
                g.sources[m0] = Some(rhs);
                g.solved = true;
                out.push((base.wrapping_add(m0 as u32), pkt));
            }
        } else if missing.len() == 2 && g.parities.len() >= 2 {
            let (m0, m1) = (missing[0], missing[1]);
            let (p0, ref d0) = g.parities[0];
            let (p1, ref d1) = g.parities[1];
            let max_len = d0.len().max(d1.len());
            let mut r0 = d0.clone();
            r0.resize(max_len, 0);
            let mut r1 = d1.clone();
            r1.resize(max_len, 0);
            for (i, src) in g.sources.iter().enumerate() {
                if let Some(buf) = src {
                    gf_mul_acc(&mut r0, buf, cauchy(p0, i as u8));
                    gf_mul_acc(&mut r1, buf, cauchy(p1, i as u8));
                }
            }
            let a11 = cauchy(p0, m0 as u8);
            let a12 = cauchy(p0, m1 as u8);
            let a21 = cauchy(p1, m0 as u8);
            let a22 = cauchy(p1, m1 as u8);
            let det = gf_mul(a11, a22) ^ gf_mul(a12, a21);
            if det == 0 {
                return Vec::new();
            }
            let inv_det = gf_inv(det);
            let mut x0 = vec![0u8; max_len];
            let mut x1 = vec![0u8; max_len];
            gf_mul_acc(&mut x0, &r0, gf_mul(inv_det, a22));
            gf_mul_acc(&mut x0, &r1, gf_mul(inv_det, a12));
            gf_mul_acc(&mut x1, &r0, gf_mul(inv_det, a21));
            gf_mul_acc(&mut x1, &r1, gf_mul(inv_det, a11));
            if let (Some(pkt0), Some(pkt1)) = (Self::unframe(&x0), Self::unframe(&x1)) {
                g.sources[m0] = Some(x0);
                g.sources[m1] = Some(x1);
                g.solved = true;
                out.push((base.wrapping_add(m0 as u32), pkt0));
                out.push((base.wrapping_add(m1 as u32), pkt1));
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Per-Lane RX / TX Reliability State
// ---------------------------------------------------------------------------

struct PendingAssembly {
    frag_cnt: usize,
    flags: u8,
    frags: Vec<Option<Vec<u8>>>,
    received: usize,
}

struct LaneRx {
    next_expected_seq: u32,
    ooo_seqs: BTreeMap<u32, ()>,
    missing_nacks: BTreeMap<u32, (Instant, Option<Instant>)>,
    assembling: BTreeMap<u32, PendingAssembly>,
    next_deliver_msg_id: u32,
    ready_msgs: BTreeMap<u32, (u8, Vec<u8>)>,
    fec_dec: RlncRxDecoder,
    unacked_pkts: u32,
    last_ack_at: Instant,
    last_echo_ts_us: u32,
    rx_bytes_window: u64,
    rx_window_start: Instant,
    last_rx_kbps: u32,
}

impl LaneRx {
    fn new(now: Instant) -> Self {
        Self {
            next_expected_seq: 0,
            ooo_seqs: BTreeMap::new(),
            missing_nacks: BTreeMap::new(),
            assembling: BTreeMap::new(),
            next_deliver_msg_id: 0,
            ready_msgs: BTreeMap::new(),
            fec_dec: RlncRxDecoder::new(),
            unacked_pkts: 0,
            last_ack_at: now,
            last_echo_ts_us: 0,
            rx_bytes_window: 0,
            rx_window_start: now,
            last_rx_kbps: 0,
        }
    }

    fn record_seq(&mut self, seq: u32, bytes_len: usize, ts_us: u32, now: Instant) -> bool {
        self.last_echo_ts_us = ts_us;
        if self.rx_bytes_window == 0 && self.last_rx_kbps == 0 {
            self.rx_window_start = now;
        }
        self.rx_bytes_window += bytes_len as u64;
        let elapsed_ms = now.duration_since(self.rx_window_start).as_millis() as u64;
        if elapsed_ms >= 200 {
            self.last_rx_kbps = ((self.rx_bytes_window * 8) / elapsed_ms.max(1)) as u32;
            self.rx_bytes_window = 0;
            self.rx_window_start = now;
        }

        let diff = seq.wrapping_sub(self.next_expected_seq) as i32;
        if diff < 0 {
            return false;
        }
        if diff == 0 {
            self.missing_nacks.remove(&seq);
            self.next_expected_seq = self.next_expected_seq.wrapping_add(1);
            while self.ooo_seqs.remove(&self.next_expected_seq).is_some() {
                self.missing_nacks.remove(&self.next_expected_seq);
                self.next_expected_seq = self.next_expected_seq.wrapping_add(1);
            }
        } else {
            if self.ooo_seqs.contains_key(&seq) {
                return false;
            }
            self.ooo_seqs.insert(seq, ());
            self.missing_nacks.remove(&seq);
            let gap = (diff as u32).min(64);
            for off in 0..gap {
                let s = self.next_expected_seq.wrapping_add(off);
                if !self.ooo_seqs.contains_key(&s) {
                    self.missing_nacks.entry(s).or_insert((now, None));
                }
            }
        }
        self.unacked_pkts += 1;
        true
    }

    fn collect_due_nacks(&mut self, now: Instant, cooldown: Duration) -> Vec<u32> {
        let next = self.next_expected_seq;
        self.missing_nacks
            .retain(|&s, _| (s.wrapping_sub(next) as i32) >= 0 && !self.ooo_seqs.contains_key(&s));
        let mut due = Vec::new();
        for (&seq, (first_seen, last_nack)) in self.missing_nacks.iter_mut() {
            if due.len() >= 16 {
                break;
            }
            if now.duration_since(*first_seen) < Duration::from_millis(4) {
                continue;
            }
            let ready = match last_nack {
                None => true,
                Some(t) => now.duration_since(*t) >= cooldown,
            };
            if ready {
                *last_nack = Some(now);
                due.push(seq);
            }
        }
        due
    }

    fn build_sack(&self, ext_sack: bool) -> SackPayload {
        let ack_seq = self.next_expected_seq;
        let max_off = if ext_sack { 1024 } else { 256 };
        let mut mask = [0u64; 16];
        for &s in self.ooo_seqs.keys() {
            let off = s.wrapping_sub(ack_seq);
            if off >= 1 && off <= max_off {
                let bit = (off - 1) as usize;
                mask[bit / 64] |= 1u64 << (bit % 64);
            }
        }
        SackPayload {
            ack_seq,
            sack_mask: mask,
            echo_ts_us: self.last_echo_ts_us,
            rx_kbps: self.last_rx_kbps,
        }
    }

    fn ingest_fragment(&mut self, hdr: SlnpHeader, payload: &[u8]) -> Vec<(u32, u8, Vec<u8>)> {
        let diff = hdr.msg_id.wrapping_sub(self.next_deliver_msg_id) as i32;
        if diff < 0 || hdr.frag_cnt == 0 || hdr.frag_idx >= hdr.frag_cnt {
            return Vec::new();
        }
        if hdr.frag_cnt == 1 {
            self.ready_msgs
                .insert(hdr.msg_id, (hdr.flags, payload.to_vec()));
        } else {
            let entry = self.assembling.entry(hdr.msg_id).or_insert_with(|| PendingAssembly {
                frag_cnt: hdr.frag_cnt as usize,
                flags: hdr.flags,
                frags: vec![None; hdr.frag_cnt as usize],
                received: 0,
            });
            let idx = hdr.frag_idx as usize;
            if idx < entry.frags.len() && entry.frags[idx].is_none() {
                entry.frags[idx] = Some(payload.to_vec());
                entry.received += 1;
            }
            if entry.received == entry.frag_cnt {
                if let Some(done) = self.assembling.remove(&hdr.msg_id) {
                    let total: usize = done.frags.iter().flatten().map(|v| v.len()).sum();
                    let mut full = Vec::with_capacity(total);
                    for f in done.frags.into_iter().flatten() {
                        full.extend_from_slice(&f);
                    }
                    self.ready_msgs.insert(hdr.msg_id, (done.flags, full));
                }
            }
        }
        let mut out = Vec::new();
        while let Some((flags, msg)) = self.ready_msgs.remove(&self.next_deliver_msg_id) {
            let id = self.next_deliver_msg_id;
            self.next_deliver_msg_id = self.next_deliver_msg_id.wrapping_add(1);
            out.push((id, flags, msg));
        }
        out
    }
}

struct InflightPkt {
    wire: Vec<u8>,
    sent_at: Instant,
    retrans_count: u8,
    sack_skip_count: u8,
}

struct LaneTx {
    next_seq: u32,
    next_msg_id: u32,
    inflight: BTreeMap<u32, InflightPkt>,
    pending_frags: VecDeque<(SlnpHeader, Vec<u8>)>,
}

impl LaneTx {
    fn new() -> Self {
        Self {
            next_seq: 0,
            next_msg_id: 0,
            inflight: BTreeMap::new(),
            pending_frags: VecDeque::new(),
        }
    }

    fn enqueue_message(&mut self, lane_id: u8, payload: &[u8], flags: u8) {
        let msg_id = self.next_msg_id;
        self.next_msg_id = self.next_msg_id.wrapping_add(1);
        if payload.is_empty() {
            self.pending_frags.push_back((
                SlnpHeader {
                    pkt_type: PKT_DATA,
                    lane_id,
                    flags,
                    seq: 0,
                    msg_id,
                    frag_idx: 0,
                    frag_cnt: 1,
                    ts_us: 0,
                },
                Vec::new(),
            ));
            return;
        }
        let chunks: Vec<&[u8]> = payload.chunks(SLNP_MAX_PAYLOAD).collect();
        let frag_cnt = chunks.len() as u16;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            self.pending_frags.push_back((
                SlnpHeader {
                    pkt_type: PKT_DATA,
                    lane_id,
                    flags,
                    seq: 0,
                    msg_id,
                    frag_idx: idx as u16,
                    frag_cnt,
                    ts_us: 0,
                },
                chunk.to_vec(),
            ));
        }
    }

    fn on_sack(&mut self, sack: SackPayload) {
        let cum: Vec<u32> = self
            .inflight
            .keys()
            .copied()
            .take_while(|&s| (s.wrapping_sub(sack.ack_seq) as i32) < 0)
            .collect();
        for s in cum {
            self.inflight.remove(&s);
        }
        if sack.sack_mask.iter().any(|&w| w != 0) {
            let mut max_off = 0u32;
            for (w_idx, &word) in sack.sack_mask.iter().enumerate() {
                if word == 0 {
                    continue;
                }
                for bit in 0..64u32 {
                    if (word & (1u64 << bit)) != 0 {
                        let off = (w_idx as u32) * 64 + bit + 1;
                        let s = sack.ack_seq.wrapping_add(off);
                        self.inflight.remove(&s);
                        if off > max_off {
                            max_off = off;
                        }
                    }
                }
            }
            for (&s, pkt) in self.inflight.iter_mut() {
                if s.wrapping_sub(sack.ack_seq) < max_off {
                    pkt.sack_skip_count = pkt.sack_skip_count.saturating_add(1);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public Session Handles
// ---------------------------------------------------------------------------

enum SlnpCmd {
    OpenInputLane {
        key_32: [u8; 32],
        reply: oneshot::Sender<Result<(), ()>>,
    },
    SendInput(Vec<u8>),
    Shutdown,
}

/// Drops the background SLNP engine cleanly when the viewer session closes.
pub struct SlnpSessionGuard {
    cmd_tx: mpsc::UnboundedSender<SlnpCmd>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SlnpSessionGuard {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(SlnpCmd::Shutdown);
        self.task.abort();
    }
}

/// Handle allowing `client.rs` to asynchronously open SLNP `LANE_INPUT` after Protocol A E2EE
/// completes, sending raw protobuf input frames with zero head-of-line blocking against video.
pub struct SlnpInputHandle {
    cmd_tx: mpsc::UnboundedSender<SlnpCmd>,
}

impl SlnpInputHandle {
    pub async fn open_input_lane(self, master_key: [u8; 32]) -> io::Result<ProtocolWriter> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(SlnpCmd::OpenInputLane {
                key_32: master_key,
                reply: tx,
            })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "SLNP engine closed"))?;
        let ok = tokio::time::timeout(Duration::from_secs(3), rx)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "SLNP LANE_INPUT open timeout"))?
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "SLNP LANE_INPUT dropped"))?;
        if ok.is_err() {
            return Err(io::Error::other("SLNP LANE_INPUT rejected"));
        }

        // Bridge `ProtocolWriter` (varint-framed bytes) -> raw protobuf bytes on SLNP `LANE_INPUT`.
        // `ProtocolWriter` stays unencrypted because SLNP `LANE_INPUT` seals every frame with
        // PQC+PSK `ExplicitNonceCipher` (or legacy AES-256-GCM `LegacyInputCipher`).
        let (client_end, mut bridge_end) = tokio::io::duplex(64 * 1024);
        let cmd_tx = self.cmd_tx;
        tokio::spawn(async move {
            while let Ok(frame) = read_varint_frame(&mut bridge_end).await {
                if cmd_tx.send(SlnpCmd::SendInput(frame)).is_err() {
                    break;
                }
            }
        });
        Ok(ProtocolWriter::from_raw_writer(Box::new(client_end)))
    }
}

async fn read_varint_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut first = [0u8; 1];
    reader.read_exact(&mut first).await?;
    let header_len = ((first[0] & 0x03) as usize) + 1;
    let mut hdr = [0u8; 4];
    hdr[0] = first[0];
    if header_len > 1 {
        reader.read_exact(&mut hdr[1..header_len]).await?;
    }
    let len = (u32::from_le_bytes(hdr) >> 2) as usize;
    if len > MAX_BRIDGE_FRAME_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SLNP bridge frame exceeds cap",
        ));
    }
    let mut buf = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut buf).await?;
    }
    Ok(buf)
}

async fn write_varint_frame<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> io::Result<()> {
    let mut pkt = Vec::with_capacity(payload.len() + 4);
    encode_frame_header(payload.len(), &mut pkt)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    pkt.extend_from_slice(payload);
    writer.write_all(&pkt).await
}

/// Establishes an SLNP v2.0 (`solunar-pulse`) session over an already-punched UDP socket.
///
/// Performs the `PKT_HELLO` / `PKT_HELLO_ACK` handshake (negotiating NIST FIPS 203
/// `X25519 + ML-KEM-768` + 1024-bit SACK when supported by the host) and returns a
/// standard `ProtocolStream` bridged to `LANE_PRIMARY` plus an `SlnpInputHandle`.
pub async fn connect_slnp_over_udp(
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    handshake_timeout: Duration,
) -> io::Result<(ProtocolStream, SlnpSessionGuard, SlnpInputHandle)> {
    let local_addr = socket.local_addr()?;
    let wan_mode = dtls_carrier::is_wan_peer(peer);
    if !wan_mode {
        socket.connect(peer).await?;
    }

    let (client_end, bridge_end) = tokio::io::duplex(256 * 1024);
    let (mut bridge_rd, mut bridge_wr) = tokio::io::split(bridge_end);

    let (primary_tx_in, mut primary_tx_rx) = mpsc::channel::<Vec<u8>>(32);
    let (primary_rx_tx, mut primary_rx_out) = mpsc::channel::<Vec<u8>>(256);
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<SlnpCmd>();
    let (hs_tx, hs_rx) = oneshot::channel::<Result<(), io::Error>>();

    // Bridge TX: ProtocolStream (varint-framed) -> SLNP LANE_PRIMARY (raw message bytes).
    let bridge_tx_task = tokio::spawn(async move {
        while let Ok(frame) = read_varint_frame(&mut bridge_rd).await {
            if primary_tx_in.send(frame).await.is_err() {
                break;
            }
        }
    });

    // Bridge RX: SLNP LANE_PRIMARY (raw message bytes) -> ProtocolStream (varint-framed).
    let bridge_rx_task = tokio::spawn(async move {
        while let Some(msg) = primary_rx_out.recv().await {
            if write_varint_frame(&mut bridge_wr, &msg).await.is_err() {
                break;
            }
        }
    });

    let sock_engine = Arc::clone(&socket);
    let engine_task = tokio::spawn(async move {
        let epoch = Instant::now();
        let now_us = |ep: Instant| -> u32 { (ep.elapsed().as_micros() & 0xFFFF_FFFF) as u32 };

        let mut pqc_client = PqcClientState::new().ok();
        let mut pqc_session: Option<SessionKeys> = None;
        let mut primary_pqc_tx: Option<ExplicitNonceCipher> = None;
        let mut primary_pqc_rx: Option<ExplicitNonceCipher> = None;
        let mut input_cipher: Option<InputLaneCipher> = None;

        let mut primary_tx = LaneTx::new();
        let mut primary_rx = LaneRx::new(epoch);
        let mut input_tx = LaneTx::new();
        let mut input_rx = LaneRx::new(epoch);

        let mut handshake_done = false;
        let mut hs_reply = Some(hs_tx);
        let mut peer_ext_sack = false;
        let mut peer_input_open = false;
        let mut pending_input_open: Option<oneshot::Sender<Result<(), ()>>> = None;
        let mut last_lane_open_at = epoch;
        let mut srtt_us: u32 = 30_000;
        let mut link = SlnpUdpLink::new(sock_engine, peer, wan_mode);
        let mut carrier_rx = dtls_carrier::DtlsCarrierRx::new();

        let hello_wire = build_hello_wire(&pqc_client, now_us(epoch));
        link.send(&hello_wire).await;
        let mut last_hello_at = Instant::now();
        let mut last_ping_at = epoch;

        let mut tick = tokio::time::interval(Duration::from_millis(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut udp_buf = vec![0u8; 65536];

        loop {
            tokio::select! {
                biased;

                cmd = cmd_rx.recv() => match cmd {
                    Some(SlnpCmd::Shutdown) | None => break,
                    Some(SlnpCmd::OpenInputLane { key_32, reply }) => {
                        input_cipher = Some(match pqc_session.as_ref() {
                            Some(km) => {
                                let lane_km = km.mix_lane_psk(LANE_INPUT, &key_32);
                                InputLaneCipher::Pqc {
                                    tx: lane_km.cipher_for(Direction::ClientToServer),
                                    rx: lane_km.cipher_for(Direction::ServerToClient),
                                }
                            }
                            None => InputLaneCipher::Legacy(LegacyInputCipher::new(key_32, true)),
                        });
                        let open_hdr = SlnpHeader {
                            pkt_type: if peer_input_open { PKT_LANE_OPEN_ACK } else { PKT_LANE_OPEN },
                            lane_id: LANE_INPUT,
                            flags: 0,
                            seq: 0,
                            msg_id: 0,
                            frag_idx: 0,
                            frag_cnt: 0,
                            ts_us: now_us(epoch),
                        };
                        link.send(&open_hdr.encode_with_payload(&[])).await;
                        if peer_input_open {
                            let _ = reply.send(Ok(()));
                        } else {
                            pending_input_open = Some(reply);
                            last_lane_open_at = Instant::now();
                        }
                    }
                    Some(SlnpCmd::SendInput(data)) => {
                        let msg_id = input_tx.next_msg_id as u64;
                        let (flags, sealed) = match input_cipher.as_mut() {
                            Some(c) => match c.seal(msg_id, &data) {
                                Some(v) => v,
                                None => continue,
                            },
                            None => (0, data),
                        };
                        input_tx.enqueue_message(LANE_INPUT, &sealed, flags);
                        let now = Instant::now();
                        while let Some((mut hdr, pay)) = input_tx.pending_frags.pop_front() {
                            hdr.seq = input_tx.next_seq;
                            input_tx.next_seq = input_tx.next_seq.wrapping_add(1);
                            hdr.ts_us = now_us(epoch);
                            let wire = hdr.encode_with_payload(&pay);
                            link.send(&wire).await;
                            input_tx.inflight.insert(
                                hdr.seq,
                                InflightPkt {
                                    wire,
                                    sent_at: now,
                                    retrans_count: 0,
                                    sack_skip_count: 0,
                                },
                            );
                        }
                    }
                },

                maybe_frame = primary_tx_rx.recv(), if handshake_done => {
                    let Some(data) = maybe_frame else { break; };
                    if let Some(ref cipher) = primary_pqc_tx {
                        let msg_id = primary_tx.next_msg_id as u64;
                        if let Ok(ct) = cipher.seal(LANE_PRIMARY, msg_id, DATA_FLAG_EXPLICIT_NONCE, &data) {
                            primary_tx.enqueue_message(LANE_PRIMARY, &ct, DATA_FLAG_EXPLICIT_NONCE);
                        }
                    } else {
                        primary_tx.enqueue_message(LANE_PRIMARY, &data, 0);
                    }
                    let now = Instant::now();
                    while let Some((mut hdr, pay)) = primary_tx.pending_frags.pop_front() {
                        hdr.seq = primary_tx.next_seq;
                        primary_tx.next_seq = primary_tx.next_seq.wrapping_add(1);
                        hdr.ts_us = now_us(epoch);
                        let wire = hdr.encode_with_payload(&pay);
                        link.send(&wire).await;
                        primary_tx.inflight.insert(
                            hdr.seq,
                            InflightPkt {
                                wire,
                                sent_at: now,
                                retrans_count: 0,
                                sack_skip_count: 0,
                            },
                        );
                    }
                },

                recv_res = link.recv(&mut udp_buf) => {
                    let (n, maybe_from) = match recv_res {
                        Ok((n, from)) if n > 0 => (n, from),
                        Ok(_) => continue,
                        Err(_) => break,
                    };
                    let Some(raw) = carrier_rx.unwrap(&udp_buf[..n]) else {
                        continue;
                    };
                    let Some((hdr, payload)) = SlnpHeader::decode(raw) else {
                        continue;
                    };
                    if let Some(from) = maybe_from {
                        if !handshake_done {
                            link.migrate_peer(from);
                        }
                    }
                    let now = Instant::now();

                    match hdr.pkt_type {
                        PKT_HELLO_ACK => {
                            peer_ext_sack = (hdr.flags & HELLO_FLAG_EXT_SACK) != 0;
                            let rtt_us = now_us(epoch).wrapping_sub(hdr.ts_us);
                            if rtt_us > 500 && rtt_us < 2_000_000 {
                                srtt_us = rtt_us;
                            }
                            if !handshake_done {
                                let mut ok = true;
                                if (hdr.flags & HELLO_FLAG_PQC_HYBRID) != 0 && !payload.is_empty() {
                                    if let Some(ref st) = pqc_client {
                                        match st.finish(payload) {
                                            Ok(km) => {
                                                primary_pqc_tx = Some(km.cipher_for(Direction::ClientToServer));
                                                primary_pqc_rx = Some(km.cipher_for(Direction::ServerToClient));
                                                pqc_session = Some(km);
                                                pqc_client = None;
                                            }
                                            Err(()) => {
                                                ok = false;
                                            }
                                        }
                                    }
                                } else {
                                    pqc_client = None;
                                    pqc_session = None;
                                }
                                if ok {
                                    handshake_done = true;
                                    link.lock_connected().await;
                                    if let Some(reply) = hs_reply.take() {
                                        let _ = reply.send(Ok(()));
                                    }
                                }
                            }
                        }
                        PKT_LANE_OPEN => {
                            if hdr.lane_id == LANE_INPUT {
                                peer_input_open = true;
                                if let Some(reply) = pending_input_open.take() {
                                    let _ = reply.send(Ok(()));
                                }
                            }
                            let ack = SlnpHeader {
                                pkt_type: PKT_LANE_OPEN_ACK,
                                lane_id: hdr.lane_id,
                                flags: 0,
                                seq: 0,
                                msg_id: 0,
                                frag_idx: 0,
                                frag_cnt: 0,
                                ts_us: hdr.ts_us,
                            };
                            link.send(&ack.encode_with_payload(&[])).await;
                        }
                        PKT_LANE_OPEN_ACK => {
                            if hdr.lane_id == LANE_INPUT {
                                peer_input_open = true;
                                if let Some(reply) = pending_input_open.take() {
                                    let _ = reply.send(Ok(()));
                                }
                            }
                        }
                        PKT_PING => {
                            let pong = SlnpHeader {
                                pkt_type: PKT_PONG,
                                lane_id: LANE_PRIMARY,
                                flags: 0,
                                seq: 0,
                                msg_id: 0,
                                frag_idx: 0,
                                frag_cnt: 0,
                                ts_us: hdr.ts_us,
                            };
                            link.send(&pong.encode_with_payload(&[])).await;
                        }
                        PKT_PONG => {
                            let rtt_us = now_us(epoch).wrapping_sub(hdr.ts_us);
                            if rtt_us > 500 && rtt_us < 2_000_000 {
                                srtt_us = (srtt_us * 7 + rtt_us) / 8;
                            }
                        }
                        PKT_PATH_CHALLENGE => {
                            if payload.len() >= PATH_CHALLENGE_MIN_LEN {
                                let resp = SlnpHeader {
                                    pkt_type: PKT_PATH_RESPONSE,
                                    lane_id: LANE_PRIMARY,
                                    flags: 0,
                                    seq: 0,
                                    msg_id: 0,
                                    frag_idx: 0,
                                    frag_cnt: 0,
                                    ts_us: hdr.ts_us,
                                };
                                link.send(&resp.encode_with_payload(&payload[..PATH_CHALLENGE_MIN_LEN])).await;
                            }
                        }
                        PKT_NACK => {
                            let tx_lane = if hdr.lane_id == LANE_INPUT {
                                &mut input_tx
                            } else {
                                &mut primary_tx
                            };
                            let cooldown = Duration::from_micros(srtt_us.max(12_000) as u64);
                            for chunk in payload.chunks_exact(4) {
                                let seq = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                                if let Some(pkt) = tx_lane.inflight.get_mut(&seq) {
                                    if now.duration_since(pkt.sent_at) >= cooldown {
                                        link.send(&pkt.wire).await;
                                        pkt.sent_at = now;
                                        pkt.retrans_count = pkt.retrans_count.saturating_add(1);
                                        pkt.sack_skip_count = 0;
                                    }
                                }
                            }
                        }
                        PKT_ACK => {
                            if let Some(sack) = SackPayload::decode(payload) {
                                if hdr.lane_id == LANE_INPUT {
                                    input_tx.on_sack(sack);
                                } else {
                                    primary_tx.on_sack(sack);
                                }
                                if sack.echo_ts_us != 0 {
                                    let rtt_us = now_us(epoch).wrapping_sub(sack.echo_ts_us);
                                    if rtt_us > 500 && rtt_us < 2_000_000 {
                                        srtt_us = (srtt_us * 7 + rtt_us) / 8;
                                    }
                                }
                            }
                        }
                        PKT_DATA => {
                            let is_input = hdr.lane_id == LANE_INPUT;
                            let rx_lane = if is_input {
                                &mut input_rx
                            } else {
                                &mut primary_rx
                            };
                            let fresh = rx_lane.record_seq(hdr.seq, raw.len(), hdr.ts_us, now);
                            let mut delivered = Vec::new();
                            if fresh {
                                delivered.extend(rx_lane.ingest_fragment(hdr, payload));
                                if !is_input {
                                    let recovered = rx_lane.fec_dec.on_source(hdr.seq, raw);
                                    for (_r_seq, r_wire) in recovered {
                                        if let Some((r_hdr, r_pay)) = SlnpHeader::decode(&r_wire) {
                                            if rx_lane.record_seq(r_hdr.seq, r_wire.len(), r_hdr.ts_us, now) {
                                                delivered.extend(rx_lane.ingest_fragment(r_hdr, r_pay));
                                            }
                                        }
                                    }
                                }
                            }
                            let should_ack = if is_input {
                                true
                            } else {
                                rx_lane.unacked_pkts >= 16
                                    || now.duration_since(rx_lane.last_ack_at) >= Duration::from_millis(4)
                            };
                            if should_ack {
                                let ext = peer_ext_sack && !is_input;
                                let sack = rx_lane.build_sack(ext);
                                let ack_hdr = SlnpHeader {
                                    pkt_type: PKT_ACK,
                                    lane_id: hdr.lane_id,
                                    flags: if ext { ACK_FLAG_EXT_SACK } else { 0 },
                                    seq: 0,
                                    msg_id: 0,
                                    frag_idx: 0,
                                    frag_cnt: 0,
                                    ts_us: now_us(epoch),
                                };
                                let ack_wire = if ext {
                                    ack_hdr.encode_with_payload(&sack.encode_ext())
                                } else {
                                    ack_hdr.encode_with_payload(&sack.encode_legacy())
                                };
                                link.send(&ack_wire).await;
                                rx_lane.unacked_pkts = 0;
                                rx_lane.last_ack_at = now;
                            }
                            if !is_input {
                                for (msg_id, flags, msg) in delivered {
                                    let plain = match primary_pqc_rx.as_ref() {
                                        Some(c) => {
                                            if (flags & DATA_FLAG_EXPLICIT_NONCE) == 0 {
                                                continue;
                                            }
                                            match c.open(LANE_PRIMARY, msg_id as u64, flags, &msg) {
                                                Ok(pt) => pt,
                                                Err(()) => continue,
                                            }
                                        }
                                        None => msg,
                                    };
                                    if primary_rx_tx.send(plain).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        PKT_FEC => {
                            if hdr.lane_id == LANE_PRIMARY {
                                primary_rx.rx_bytes_window += raw.len() as u64;
                                if let Some(parity) = FecParity::decode(payload) {
                                    let recovered = primary_rx.fec_dec.on_parity(parity);
                                    let mut delivered = Vec::new();
                                    for (_r_seq, r_wire) in recovered {
                                        if let Some((r_hdr, r_pay)) = SlnpHeader::decode(&r_wire) {
                                            if primary_rx.record_seq(r_hdr.seq, r_wire.len(), r_hdr.ts_us, now) {
                                                delivered.extend(primary_rx.ingest_fragment(r_hdr, r_pay));
                                            }
                                        }
                                    }
                                    if !delivered.is_empty() {
                                        let ext = peer_ext_sack;
                                        let sack = primary_rx.build_sack(ext);
                                        let ack_hdr = SlnpHeader {
                                            pkt_type: PKT_ACK,
                                            lane_id: LANE_PRIMARY,
                                            flags: if ext { ACK_FLAG_EXT_SACK } else { 0 },
                                            seq: 0,
                                            msg_id: 0,
                                            frag_idx: 0,
                                            frag_cnt: 0,
                                            ts_us: now_us(epoch),
                                        };
                                        let ack_wire = if ext {
                                            ack_hdr.encode_with_payload(&sack.encode_ext())
                                        } else {
                                            ack_hdr.encode_with_payload(&sack.encode_legacy())
                                        };
                                        link.send(&ack_wire).await;
                                        primary_rx.unacked_pkts = 0;
                                        primary_rx.last_ack_at = now;
                                        for (msg_id, flags, msg) in delivered {
                                            let plain = match primary_pqc_rx.as_ref() {
                                                Some(c) => {
                                                    if (flags & DATA_FLAG_EXPLICIT_NONCE) == 0 {
                                                        continue;
                                                    }
                                                    match c.open(LANE_PRIMARY, msg_id as u64, flags, &msg) {
                                                        Ok(pt) => pt,
                                                        Err(()) => continue,
                                                    }
                                                }
                                                None => msg,
                                            };
                                            if primary_rx_tx.send(plain).await.is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                },

                _ = tick.tick() => {
                    let now = Instant::now();
                    if !handshake_done {
                        if now.duration_since(last_hello_at) >= Duration::from_millis(50) {
                            let hello_wire = build_hello_wire(&pqc_client, now_us(epoch));
                            link.send(&hello_wire).await;
                            last_hello_at = now;
                        }
                        continue;
                    }

                    if pending_input_open.is_some()
                        && now.duration_since(last_lane_open_at) >= Duration::from_millis(100)
                    {
                        let open_hdr = SlnpHeader {
                            pkt_type: PKT_LANE_OPEN,
                            lane_id: LANE_INPUT,
                            flags: 0,
                            seq: 0,
                            msg_id: 0,
                            frag_idx: 0,
                            frag_cnt: 0,
                            ts_us: now_us(epoch),
                        };
                        link.send(&open_hdr.encode_with_payload(&[])).await;
                        last_lane_open_at = now;
                    }

                    // Periodic keepalive + RTT probe every 250ms.
                    if now.duration_since(last_ping_at) >= Duration::from_millis(250) {
                        let ping = SlnpHeader {
                            pkt_type: PKT_PING,
                            lane_id: LANE_PRIMARY,
                            flags: 0,
                            seq: 0,
                            msg_id: 0,
                            frag_idx: 0,
                            frag_cnt: 0,
                            ts_us: now_us(epoch),
                        };
                        link.send(&ping.encode_with_payload(&[])).await;
                        last_ping_at = now;
                    }

                    // Surgical 4ms NACK emitter on LANE_PRIMARY.
                    let nack_cd = Duration::from_micros(srtt_us.max(15_000) as u64);
                    let due_nacks = primary_rx.collect_due_nacks(now, nack_cd);
                    if !due_nacks.is_empty() {
                        let mut pay = Vec::with_capacity(due_nacks.len() * 4);
                        for s in due_nacks {
                            pay.extend_from_slice(&s.to_le_bytes());
                        }
                        let nack_hdr = SlnpHeader {
                            pkt_type: PKT_NACK,
                            lane_id: LANE_PRIMARY,
                            flags: 0,
                            seq: 0,
                            msg_id: 0,
                            frag_idx: 0,
                            frag_cnt: 0,
                            ts_us: now_us(epoch),
                        };
                        link.send(&nack_hdr.encode_with_payload(&pay)).await;
                    }

                    // Flush delayed ACKs (4ms on primary, 2ms on input).
                    for (lane_id, rx_lane, delay) in [
                        (LANE_PRIMARY, &mut primary_rx, Duration::from_millis(4)),
                        (LANE_INPUT, &mut input_rx, Duration::from_millis(2)),
                    ] {
                        if rx_lane.unacked_pkts > 0 && now.duration_since(rx_lane.last_ack_at) >= delay {
                            let ext = peer_ext_sack && lane_id == LANE_PRIMARY;
                            let sack = rx_lane.build_sack(ext);
                            let ack_hdr = SlnpHeader {
                                pkt_type: PKT_ACK,
                                lane_id,
                                flags: if ext { ACK_FLAG_EXT_SACK } else { 0 },
                                seq: 0,
                                msg_id: 0,
                                frag_idx: 0,
                                frag_cnt: 0,
                                ts_us: now_us(epoch),
                            };
                            let wire = if ext {
                                ack_hdr.encode_with_payload(&sack.encode_ext())
                            } else {
                                ack_hdr.encode_with_payload(&sack.encode_legacy())
                            };
                            link.send(&wire).await;
                            rx_lane.unacked_pkts = 0;
                            rx_lane.last_ack_at = now;
                        }
                    }

                    // Selective SACK fast-retransmit + RTO for outbound frames.
                    // LANE_INPUT uses skip threshold 2 (matching solunar-pulse 2.0.1); LANE_PRIMARY uses 3.
                    let rto = Duration::from_micros((srtt_us.saturating_mul(3)).clamp(40_000, 300_000) as u64);
                    let fast_age = Duration::from_micros(srtt_us.max(20_000) as u64);
                    for (skip_thresh, tx_lane) in [(2u8, &mut input_tx), (3u8, &mut primary_tx)] {
                        let mut budget = 6usize;
                        for pkt in tx_lane.inflight.values_mut() {
                            if budget == 0 {
                                break;
                            }
                            let age = now.duration_since(pkt.sent_at);
                            let backoff = (rto * (1u32 << pkt.retrans_count.min(2)))
                                .min(Duration::from_millis(600));
                            if (pkt.sack_skip_count >= skip_thresh && age >= fast_age) || age >= backoff {
                                link.send(&pkt.wire).await;
                                pkt.sent_at = now;
                                pkt.retrans_count = pkt.retrans_count.saturating_add(1);
                                pkt.sack_skip_count = 0;
                                budget -= 1;
                            }
                        }
                    }
                }
            }
        }

        bridge_tx_task.abort();
        bridge_rx_task.abort();
    });

    match tokio::time::timeout(handshake_timeout, hs_rx).await {
        Ok(Ok(Ok(()))) => {
            let stream = ProtocolStream::from_duplex(client_end, local_addr);
            let guard = SlnpSessionGuard {
                cmd_tx: cmd_tx.clone(),
                task: engine_task,
            };
            let input_handle = SlnpInputHandle { cmd_tx };
            Ok((stream, guard, input_handle))
        }
        Ok(Ok(Err(e))) => {
            engine_task.abort();
            Err(e)
        }
        Ok(Err(_)) => {
            engine_task.abort();
            Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "SLNP engine exited during handshake",
            ))
        }
        Err(_) => {
            engine_task.abort();
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "SLNP PKT_HELLO handshake timed out",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fips203::traits::Encaps;

    #[test]
    fn slnp_header_and_sack_roundtrip() {
        let hdr = SlnpHeader {
            pkt_type: PKT_DATA,
            lane_id: LANE_PRIMARY,
            flags: DATA_FLAG_EXPLICIT_NONCE,
            seq: 42,
            msg_id: 7,
            frag_idx: 1,
            frag_cnt: 3,
            ts_us: 123_456,
        };
        let wire = hdr.encode_with_payload(b"solunar");
        let (dec, pay) = SlnpHeader::decode(&wire).unwrap();
        assert_eq!(dec, hdr);
        assert_eq!(pay, b"solunar");

        let mut mask = [0u64; 16];
        mask[0] = 0b10101;
        mask[15] = 1u64 << 63;
        let sack = SackPayload {
            ack_seq: 100,
            sack_mask: mask,
            echo_ts_us: 999,
            rx_kbps: 45_000,
        };
        assert_eq!(SackPayload::decode(&sack.encode_ext()).unwrap(), sack);
        let legacy = SackPayload::decode(&sack.encode_legacy()).unwrap();
        assert_eq!(legacy.ack_seq, 100);
        assert_eq!(legacy.sack_mask[0], 0b10101);
        assert_eq!(legacy.rx_kbps, 45_000);
    }

    #[test]
    fn fips203_hybrid_handshake_and_explicit_nonce_cipher_roundtrip() {
        let cli = PqcClientState::new().unwrap();
        assert_eq!(cli.client_hello.len(), PQC_CLIENT_HELLO_LEN);
        assert_eq!(cli.client_hello[0], SUITE_X25519_MLKEM768);

        // Simulate SolunarDesk-1.0.0 server response
        let cli_x: [u8; 32] = cli.client_hello[1..33].try_into().unwrap();
        let ek_arr: [u8; MLKEM768_EK_LEN] = cli.client_hello[33..].try_into().unwrap();
        let ek = ml_kem_768::EncapsKey::try_from_bytes(ek_arr).unwrap();
        let (srv_ml_ss, ct) = ek.try_encaps().unwrap();

        let srv_x_sk = X25519StaticSecret::random_from_rng(OsRng);
        let srv_x_pk = X25519PublicKey::from(&srv_x_sk);
        let srv_x_ss = srv_x_sk.diffie_hellman(&X25519PublicKey::from(cli_x));

        let mut srv_hello = Vec::with_capacity(PQC_SERVER_HELLO_LEN);
        srv_hello.push(SUITE_X25519_MLKEM768);
        srv_hello.extend_from_slice(srv_x_pk.as_bytes());
        srv_hello.extend_from_slice(&ct.into_bytes());

        let mut srv_ikm = [0u8; 64];
        srv_ikm[0..32].copy_from_slice(srv_x_ss.as_bytes());
        srv_ikm[32..64].copy_from_slice(&srv_ml_ss.into_bytes());
        let srv_km = SessionKeys::derive(&srv_ikm, &cli.client_hello, &srv_hello).unwrap();
        let cli_km = cli.finish(&srv_hello).unwrap();

        assert_eq!(cli_km.c2s_key, srv_km.c2s_key);
        assert_eq!(cli_km.s2c_key, srv_km.s2c_key);
        assert_eq!(cli_km.c2s_salt, srv_km.c2s_salt);
        assert_eq!(cli_km.s2c_salt, srv_km.s2c_salt);

        let c_tx = cli_km.cipher_for(Direction::ClientToServer);
        let s_rx = srv_km.cipher_for(Direction::ClientToServer);
        let sealed = c_tx
            .seal(LANE_PRIMARY, 9, DATA_FLAG_EXPLICIT_NONCE, b"hello-slnp-v2")
            .unwrap();
        assert_eq!(
            s_rx.open(LANE_PRIMARY, 9, DATA_FLAG_EXPLICIT_NONCE, &sealed)
                .unwrap(),
            b"hello-slnp-v2"
        );

        // Verify PSK-bound LANE_INPUT isolation
        let psk = [0x5Au8; 32];
        let cli_in = cli_km.mix_lane_psk(LANE_INPUT, &psk);
        let srv_in = srv_km.mix_lane_psk(LANE_INPUT, &psk);
        let in_ct = cli_in
            .cipher_for(Direction::ClientToServer)
            .seal(LANE_INPUT, 3, DATA_FLAG_EXPLICIT_NONCE, b"mouse-move")
            .unwrap();
        assert_eq!(
            srv_in
                .cipher_for(Direction::ClientToServer)
                .open(LANE_INPUT, 3, DATA_FLAG_EXPLICIT_NONCE, &in_ct)
                .unwrap(),
            b"mouse-move"
        );
    }

    #[test]
    fn rlnc_fec_recovers_two_missing_packets_zero_rtt() {
        let pkts: Vec<Vec<u8>> = (0..6u8)
            .map(|i| vec![i.wrapping_mul(29).wrapping_add(7); 80 + (i as usize) * 13])
            .collect();
        let framed: Vec<Vec<u8>> = pkts.iter().map(|p| RlncRxDecoder::frame_pkt(p)).collect();
        let max_len = framed.iter().map(|v| v.len()).max().unwrap();

        let make_parity = |p_idx: u8| -> FecParity {
            let mut coded = vec![0u8; max_len];
            for (s_idx, src) in framed.iter().enumerate() {
                gf_mul_acc(&mut coded, src, cauchy(p_idx, s_idx as u8));
            }
            FecParity {
                base_seq: 500,
                group_len: 6,
                parity_idx: p_idx,
                coded,
            }
        };

        let mut dec = RlncRxDecoder::new();
        for (i, p) in pkts.iter().enumerate() {
            if i == 1 || i == 4 {
                continue;
            }
            assert!(dec.on_source(500 + i as u32, p).is_empty());
        }
        assert!(dec.on_parity(make_parity(0)).is_empty());
        let mut rec = dec.on_parity(make_parity(1));
        rec.sort_by_key(|(s, _)| *s);
        assert_eq!(rec, vec![(501, pkts[1].clone()), (504, pkts[4].clone())]);
    }

    #[test]
    fn fragment_reassembly_and_extended_sack() {
        let now = Instant::now();
        let mut rx = LaneRx::new(now);

        // Deliver frag 1 first, then frag 0 of msg 0
        assert!(rx.record_seq(1, 500, 100, now));
        let h1 = SlnpHeader {
            pkt_type: PKT_DATA,
            lane_id: LANE_PRIMARY,
            flags: 0,
            seq: 1,
            msg_id: 0,
            frag_idx: 1,
            frag_cnt: 2,
            ts_us: 100,
        };
        assert!(rx.ingest_fragment(h1, b"world").is_empty());

        let sack = rx.build_sack(true);
        assert_eq!(sack.ack_seq, 0);
        assert_eq!(sack.sack_mask[0] & 1, 1); // seq 1 is at offset 1 -> bit 0

        assert!(rx.record_seq(0, 500, 90, now));
        let h0 = SlnpHeader {
            seq: 0,
            frag_idx: 0,
            ..h1
        };
        let out = rx.ingest_fragment(h0, b"hello ").pop().unwrap();
        assert_eq!(out.0, 0);
        assert_eq!(out.2, b"hello world");
        assert_eq!(rx.build_sack(true).ack_seq, 2);
    }

    #[test]
    fn dtls_carrier_wan_handshake_fragmentation_and_appdata_roundtrip() {
        use dtls_carrier::{is_wan_peer, DtlsCarrierRx, DtlsCarrierTx};

        assert!(is_wan_peer("203.0.113.10:50000".parse().unwrap()));
        assert!(!is_wan_peer("192.168.1.10:50000".parse().unwrap()));
        assert!(!is_wan_peer("127.0.0.1:50000".parse().unwrap()));
        assert!(!is_wan_peer("[fe80::1]:50000".parse().unwrap()));
        assert!(is_wan_peer("[2606:4700:4700::1111]:50000".parse().unwrap()));

        // 1241B FIPS 203 PKT_HELLO -> 3 DTLS Handshake fragments (625, 625, 66)
        let pqc = PqcClientState::new().unwrap();
        let hello_wire = build_hello_wire(&Some(pqc), 42);
        assert_eq!(hello_wire.len(), SLNP_HEADER_LEN + PQC_CLIENT_HELLO_LEN);

        let mut tx = DtlsCarrierTx::new(true);
        let mut rx = DtlsCarrierRx::new();
        let mut frags = Vec::new();
        tx.wrap_into(&hello_wire, &mut frags);
        assert_eq!(frags.len(), 3);
        assert_eq!(frags[0].len(), 625);
        assert_eq!(frags[1].len(), 625);
        assert_eq!(frags[2].len(), 66);

        // Out-of-order reassembly: frag 2, frag 0, then frag 1
        assert!(rx.unwrap(&frags[2]).is_none());
        assert!(rx.unwrap(&frags[0]).is_none());
        assert_eq!(rx.unwrap(&frags[1]).unwrap(), hello_wire.as_slice());
        // Duplicate fragment after completion is ignored
        assert!(rx.unwrap(&frags[1]).is_none());

        // AppData roundtrip for PKT_DATA
        let data_wire = SlnpHeader {
            pkt_type: PKT_DATA,
            lane_id: LANE_PRIMARY,
            flags: DATA_FLAG_EXPLICIT_NONCE,
            seq: 1,
            msg_id: 0,
            frag_idx: 0,
            frag_cnt: 1,
            ts_us: 99,
        }
        .encode_with_payload(b"video-frame");
        tx.wrap_into(&data_wire, &mut frags);
        assert_eq!(frags.len(), 1);
        assert_eq!(frags[0][0], dtls_carrier::DTLS_CONTENT_APP_DATA);
        assert_eq!(rx.unwrap(&frags[0]).unwrap(), data_wire.as_slice());

        // Raw SLNP zero-copy passthrough (LAN / legacy 1.0.0 peer)
        assert_eq!(rx.unwrap(&data_wire).unwrap(), data_wire.as_slice());
    }

    #[tokio::test]
    async fn slnp_udp_link_migrates_unconnected_peer_and_locks() {
        let cli_sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let cli_addr = cli_sock.local_addr().unwrap();
        let initial_peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let migrated_peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let migrated_addr = migrated_peer.local_addr().unwrap();

        // Force wan_mode = true so SlnpUdpLink starts unconnected (send_to / recv_from).
        let mut link = SlnpUdpLink::new(cli_sock, initial_peer.local_addr().unwrap(), true);
        assert!(!link.connected);

        let hello = SlnpHeader {
            pkt_type: PKT_HELLO,
            lane_id: LANE_PRIMARY,
            flags: 0,
            seq: 0,
            msg_id: 0,
            frag_idx: 0,
            frag_cnt: 0,
            ts_us: 1,
        }
        .encode_with_payload(&[]);
        link.send(&hello).await;

        let mut buf = [0u8; 2048];
        let (n, _) = initial_peer.recv_from(&mut buf).await.unwrap();
        assert!(n > 0);

        // Simulate a peer-reflexive reply arriving from a different NAT egress port.
        let ack = SlnpHeader {
            pkt_type: PKT_HELLO_ACK,
            lane_id: LANE_PRIMARY,
            flags: 0,
            seq: 0,
            msg_id: 0,
            frag_idx: 0,
            frag_cnt: 0,
            ts_us: 1,
        }
        .encode_with_payload(&[]);
        migrated_peer.send_to(&ack, cli_addr).await.unwrap();

        let (rn, maybe_from) = link.recv(&mut buf).await.unwrap();
        assert!(rn > 0);
        let from = maybe_from.expect("unconnected link returns sender addr");
        assert_eq!(from, migrated_addr);
        link.migrate_peer(from);
        link.lock_connected().await;
        assert!(link.connected);
        assert_eq!(link.active_peer, migrated_addr);

        // Subsequent sends go to the migrated peer via connected socket.
        let ping = SlnpHeader {
            pkt_type: PKT_PING,
            lane_id: LANE_PRIMARY,
            flags: 0,
            seq: 0,
            msg_id: 0,
            frag_idx: 0,
            frag_cnt: 0,
            ts_us: 2,
        }
        .encode_with_payload(&[]);
        link.send(&ping).await;
        let (pn, _) = migrated_peer.recv_from(&mut buf).await.unwrap();
        assert!(pn > 0);
    }
}
