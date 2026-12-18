//! Clean-room pure-Rust cryptographic primitives for SolunarDesk Mobile:
//! - AES-256-GCM for SLNP Priority-0/1/2 data plane encryption
//! - Curve25519 + XSalsa20-Poly1305 (NaCl compatible) for session handshake

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use crypto_box::{PublicKey, SalsaBox, SecretKey};
use rand::rngs::OsRng;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("encryption failed")]
    EncryptFailed,
    #[error("decryption failed")]
    DecryptFailed,
    #[error("invalid key length")]
    InvalidKeyLength,
}

/// Stateless AES-256-GCM cipher for SLNP datagram payloads.
pub struct SlnpCipher {
    cipher: Aes256Gcm,
}

impl SlnpCipher {
    pub fn from_key(key_bytes: &[u8; 32]) -> Self {
        let key = Key::<Aes256Gcm>::from_slice(key_bytes);
        Self {
            cipher: Aes256Gcm::new(key),
        }
    }

    pub fn encrypt(&self, lane: u8, seq: u32, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce_bytes = Self::make_nonce(lane, seq);
        let nonce = Nonce::from_slice(&nonce_bytes);
        self.cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| CryptoError::EncryptFailed)
    }

    pub fn decrypt(&self, lane: u8, seq: u32, ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce_bytes = Self::make_nonce(lane, seq);
        let nonce = Nonce::from_slice(&nonce_bytes);
        self.cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| CryptoError::DecryptFailed)
    }

    fn make_nonce(lane: u8, seq: u32) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[0] = lane;
        nonce[8..12].copy_from_slice(&seq.to_le_bytes());
        nonce
    }
}

/// Ephemeral Curve25519 keypair for NaCl-compatible peer handshake.
pub struct EphemeralHandshake {
    secret: SecretKey,
}

impl EphemeralHandshake {
    pub fn generate() -> Self {
        Self {
            secret: SecretKey::generate(&mut OsRng),
        }
    }

    pub fn public_bytes(&self) -> [u8; 32] {
        *self.secret.public_key().as_bytes()
    }

    pub fn seal_for_peer(
        &self,
        peer_public: &[u8; 32],
        nonce24: &[u8; 24],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let pk = PublicKey::from(*peer_public);
        let sbox = SalsaBox::new(&pk, &self.secret);
        sbox.encrypt(nonce24.into(), plaintext)
            .map_err(|_| CryptoError::EncryptFailed)
    }

    pub fn open_from_peer(
        &self,
        peer_public: &[u8; 32],
        nonce24: &[u8; 24],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let pk = PublicKey::from(*peer_public);
        let sbox = SalsaBox::new(&pk, &self.secret);
        sbox.decrypt(nonce24.into(), ciphertext)
            .map_err(|_| CryptoError::DecryptFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slnp_aes_gcm_roundtrip() {
        let cipher = SlnpCipher::from_key(&[0x42; 32]);
        let ct = cipher.encrypt(1, 99, b"input-event").unwrap();
        let pt = cipher.decrypt(1, 99, &ct).unwrap();
        assert_eq!(pt, b"input-event");
        assert!(cipher.decrypt(1, 100, &ct).is_err());
    }

    #[test]
    fn nacl_ephemeral_box_roundtrip() {
        let alice = EphemeralHandshake::generate();
        let bob = EphemeralHandshake::generate();
        let nonce = [7u8; 24];
        let ct = alice
            .seal_for_peer(&bob.public_bytes(), &nonce, b"session-key-32b")
            .unwrap();
        let pt = bob
            .open_from_peer(&alice.public_bytes(), &nonce, &ct)
            .unwrap();
        assert_eq!(pt, b"session-key-32b");
    }
}
