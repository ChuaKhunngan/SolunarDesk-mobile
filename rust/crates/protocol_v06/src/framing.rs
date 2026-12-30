//! Clean-room Protocol A TCP length-prefixed framing and XSalsa20-Poly1305 stream cipher.

use crate::blake2b::blake2b_256_keyed;
use crypto_secretbox::aead::{Aead, KeyInit};
use crypto_secretbox::{Nonce, XSalsa20Poly1305};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub const KX_VERSION_LATEST: u32 = 1;
const KX_SPLIT_CONTEXT: &[u8] = b"rdkx-spl";
const KX_DIR_INITIATOR: u8 = 1;
const KX_DIR_RESPONDER: u8 = 2;

/// Maximum single frame size accepted (32 MiB guard against malformed headers).
const MAX_FRAME_LEN: usize = 32 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum FramingError {
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
    #[error("frame exceeds maximum size ({0} bytes)")]
    FrameTooLarge(usize),
    #[error("stream closed unexpectedly")]
    UnexpectedEof,
    #[error("invalid transcript public key length")]
    InvalidTranscriptKey,
    #[error("frame decryption failed")]
    DecryptionFailed,
    #[error("frame encryption failed")]
    EncryptionFailed,
}

#[derive(Debug, Clone, Copy)]
pub struct KxTranscript<'a> {
    pub initiator_pk: &'a [u8],
    pub responder_pk: &'a [u8],
    pub advertised: u32,
    pub picked: u32,
}

pub struct SendCipher {
    cipher: XSalsa20Poly1305,
    seq: u64,
}

impl SendCipher {
    #[inline]
    fn make_nonce(seq: u64) -> Nonce {
        let mut raw = [0u8; 24];
        raw[..8].copy_from_slice(&seq.to_le_bytes());
        *Nonce::from_slice(&raw)
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, FramingError> {
        self.seq = self.seq.wrapping_add(1);
        let nonce = Self::make_nonce(self.seq);
        self.cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| FramingError::EncryptionFailed)
    }
}

pub struct RecvCipher {
    cipher: XSalsa20Poly1305,
    seq: u64,
}

impl RecvCipher {
    #[inline]
    fn make_nonce(seq: u64) -> Nonce {
        let mut raw = [0u8; 24];
        raw[..8].copy_from_slice(&seq.to_le_bytes());
        *Nonce::from_slice(&raw)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, FramingError> {
        if ciphertext.len() <= 1 {
            return Ok(ciphertext.to_vec());
        }
        self.seq = self.seq.wrapping_add(1);
        let nonce = Self::make_nonce(self.seq);
        self.cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| FramingError::DecryptionFailed)
    }
}

pub struct StreamCipher {
    send: SendCipher,
    recv: RecvCipher,
}

impl StreamCipher {
    pub fn new_v0(key: [u8; 32]) -> Self {
        Self {
            send: SendCipher {
                cipher: XSalsa20Poly1305::new((&key).into()),
                seq: 0,
            },
            recv: RecvCipher {
                cipher: XSalsa20Poly1305::new((&key).into()),
                seq: 0,
            },
        }
    }

    pub fn new_v1_split(
        master_key: [u8; 32],
        is_initiator: bool,
        transcript: &KxTranscript<'_>,
    ) -> Result<Self, FramingError> {
        if transcript.initiator_pk.len() != 32 || transcript.responder_pk.len() != 32 {
            return Err(FramingError::InvalidTranscriptKey);
        }
        let adv = transcript.advertised.to_le_bytes();
        let pick = transcript.picked.to_le_bytes();
        let init_key = blake2b_256_keyed(
            &master_key,
            &[
                KX_SPLIT_CONTEXT,
                &[KX_DIR_INITIATOR],
                &adv,
                &pick,
                transcript.initiator_pk,
                transcript.responder_pk,
            ],
        );
        let resp_key = blake2b_256_keyed(
            &master_key,
            &[
                KX_SPLIT_CONTEXT,
                &[KX_DIR_RESPONDER],
                &adv,
                &pick,
                transcript.initiator_pk,
                transcript.responder_pk,
            ],
        );
        let (send_raw, recv_raw) = if is_initiator {
            (init_key, resp_key)
        } else {
            (resp_key, init_key)
        };
        Ok(Self {
            send: SendCipher {
                cipher: XSalsa20Poly1305::new((&send_raw).into()),
                seq: 0,
            },
            recv: RecvCipher {
                cipher: XSalsa20Poly1305::new((&recv_raw).into()),
                seq: 0,
            },
        })
    }

    #[allow(dead_code)]
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, FramingError> {
        self.send.encrypt(plaintext)
    }

    #[allow(dead_code)]
    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, FramingError> {
        self.recv.decrypt(ciphertext)
    }

    pub fn split(self) -> (SendCipher, RecvCipher) {
        (self.send, self.recv)
    }
}

/// Encodes the 1..=4 byte little-endian variable length header used on Protocol A streams.
pub fn encode_frame_header(len: usize, out: &mut Vec<u8>) -> Result<(), FramingError> {
    if len > 0x3FFF_FFFF || len > MAX_FRAME_LEN {
        return Err(FramingError::FrameTooLarge(len));
    }
    if len <= 0x3F {
        out.push((len << 2) as u8);
    } else if len <= 0x3FFF {
        let v = ((len as u16) << 2) | 0x1;
        out.extend_from_slice(&v.to_le_bytes());
    } else if len <= 0x3F_FFFF {
        let v = ((len as u32) << 2) | 0x2;
        out.extend_from_slice(&v.to_le_bytes()[..3]);
    } else {
        let v = ((len as u32) << 2) | 0x3;
        out.extend_from_slice(&v.to_le_bytes());
    }
    Ok(())
}

async fn write_framed<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    cipher: Option<&mut SendCipher>,
    payload: &[u8],
) -> Result<(), FramingError> {
    let encrypted;
    let body = if let Some(c) = cipher {
        encrypted = c.encrypt(payload)?;
        encrypted.as_slice()
    } else {
        payload
    };

    let mut packet = Vec::with_capacity(body.len() + 4);
    encode_frame_header(body.len(), &mut packet)?;
    packet.extend_from_slice(body);
    writer.write_all(&packet).await?;
    Ok(())
}

async fn read_framed<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    cipher: Option<&mut RecvCipher>,
) -> Result<Vec<u8>, FramingError> {
    let mut first = [0u8; 1];
    match reader.read_exact(&mut first).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
            return Err(FramingError::UnexpectedEof);
        }
        Err(e) => return Err(FramingError::Io(e)),
    }
    let header_len = ((first[0] & 0x03) as usize) + 1;
    let mut header_bytes = [0u8; 4];
    header_bytes[0] = first[0];
    if header_len > 1 {
        reader
            .read_exact(&mut header_bytes[1..header_len])
            .await
            .map_err(|e| {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    FramingError::UnexpectedEof
                } else {
                    FramingError::Io(e)
                }
            })?;
    }
    let frame_len = (u32::from_le_bytes(header_bytes) >> 2) as usize;
    if frame_len > MAX_FRAME_LEN {
        return Err(FramingError::FrameTooLarge(frame_len));
    }

    let mut buf = vec![0u8; frame_len];
    if frame_len > 0 {
        reader.read_exact(&mut buf).await.map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                FramingError::UnexpectedEof
            } else {
                FramingError::Io(e)
            }
        })?;
    }

    if let Some(c) = cipher {
        c.decrypt(&buf)
    } else {
        Ok(buf)
    }
}

pub struct ProtocolReader {
    reader: Box<dyn AsyncRead + Unpin + Send>,
    cipher: Option<RecvCipher>,
}

impl ProtocolReader {
    pub async fn recv_frame(&mut self) -> Result<Vec<u8>, FramingError> {
        read_framed(&mut self.reader, self.cipher.as_mut()).await
    }
}

pub struct ProtocolWriter {
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    cipher: Option<SendCipher>,
}

impl ProtocolWriter {
    pub fn from_raw_writer(writer: Box<dyn AsyncWrite + Unpin + Send>) -> Self {
        Self {
            writer,
            cipher: None,
        }
    }

    pub async fn send_frame(&mut self, payload: &[u8]) -> Result<(), FramingError> {
        write_framed(&mut self.writer, self.cipher.as_mut(), payload).await
    }

    pub async fn shutdown(&mut self) -> io::Result<()> {
        self.writer.shutdown().await
    }
}

pub struct ProtocolStream {
    reader: Box<dyn AsyncRead + Unpin + Send>,
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    local_addr: SocketAddr,
    cipher: Option<StreamCipher>,
}

pub type ProtocolTcpStream = ProtocolStream;

impl ProtocolStream {
    pub fn from_tcp(stream: TcpStream) -> io::Result<Self> {
        let _ = stream.set_nodelay(true);
        let local_addr = stream.local_addr()?;
        let (r, w) = stream.into_split();
        Ok(Self {
            reader: Box::new(r),
            writer: Box::new(w),
            local_addr,
            cipher: None,
        })
    }

    pub fn from_kcp(stream: kcp_sys::stream::KcpStream, local_addr: SocketAddr) -> Self {
        let (r, w) = tokio::io::split(stream);
        Self {
            reader: Box::new(r),
            writer: Box::new(w),
            local_addr,
            cipher: None,
        }
    }

    pub fn from_duplex(stream: tokio::io::DuplexStream, local_addr: SocketAddr) -> Self {
        let (r, w) = tokio::io::split(stream);
        Self {
            reader: Box::new(r),
            writer: Box::new(w),
            local_addr,
            cipher: None,
        }
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    #[allow(dead_code)]
    pub fn is_secured(&self) -> bool {
        self.cipher.is_some()
    }

    pub fn enable_cipher(&mut self, cipher: StreamCipher) {
        self.cipher = Some(cipher);
    }

    pub fn into_split(self) -> (ProtocolReader, ProtocolWriter) {
        let (send_cipher, recv_cipher) = match self.cipher {
            Some(c) => {
                let (s, r) = c.split();
                (Some(s), Some(r))
            }
            None => (None, None),
        };
        (
            ProtocolReader {
                reader: self.reader,
                cipher: recv_cipher,
            },
            ProtocolWriter {
                writer: self.writer,
                cipher: send_cipher,
            },
        )
    }

    pub async fn send_frame(&mut self, payload: &[u8]) -> Result<(), FramingError> {
        let send_cipher = self.cipher.as_mut().map(|c| &mut c.send);
        write_framed(&mut self.writer, send_cipher, payload).await
    }

    pub async fn recv_frame(&mut self) -> Result<Vec<u8>, FramingError> {
        let recv_cipher = self.cipher.as_mut().map(|c| &mut c.recv);
        read_framed(&mut self.reader, recv_cipher).await
    }

    pub async fn recv_frame_timeout(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, FramingError> {
        match tokio::time::timeout(timeout, self.recv_frame()).await {
            Ok(Ok(frame)) => Ok(Some(frame)),
            Ok(Err(FramingError::UnexpectedEof)) => Ok(None),
            Ok(Err(e)) => Err(e),
            Err(_) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }

    #[test]
    fn cipher_v0_matches_wire_vector() {
        let mut c = StreamCipher::new_v0([0x11u8; 32]);
        let sealed = c.encrypt(b"hello").unwrap();
        assert_eq!(
            hex(&sealed),
            "3b768f827fdcc4af555b9e42533be6611e2c333481"
        );
    }

    #[test]
    fn cipher_v1_split_roundtrip_and_isolation() {
        let key = [0x42u8; 32];
        let t = KxTranscript {
            initiator_pk: &[0x22u8; 32],
            responder_pk: &[0x33u8; 32],
            advertised: 1,
            picked: 1,
        };
        let mut init = StreamCipher::new_v1_split(key, true, &t).unwrap();
        let mut resp = StreamCipher::new_v1_split(key, false, &t).unwrap();

        let ct = init.encrypt(b"solunardesk").unwrap();
        assert_eq!(resp.decrypt(&ct).unwrap(), b"solunardesk");

        let reply = resp.encrypt(b"ack").unwrap();
        assert_eq!(init.decrypt(&reply).unwrap(), b"ack");
    }

    #[test]
    fn header_encoding_boundaries() {
        let mut out = Vec::new();
        encode_frame_header(0, &mut out).unwrap();
        assert_eq!(out, vec![0x00]);

        out.clear();
        encode_frame_header(0x3F, &mut out).unwrap();
        assert_eq!(out, vec![0xFC]);

        out.clear();
        encode_frame_header(0x40, &mut out).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0] & 0x03, 1);

        out.clear();
        encode_frame_header(0x4000, &mut out).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0] & 0x03, 2);
    }
}
