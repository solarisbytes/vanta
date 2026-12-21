//! Cloud backup end-to-end encryption (E2EE) codec.
//!
//! Envelope layout (fixed version 1):
//! ```text
//! VANTAENC (8 B) | version=0x01 (1 B) | salt (16 B) | nonce (24 B) | ciphertext+tag
//! ```
//! Plaintext is gzip-compressed before encryption and the entire 49-byte header
//! is authenticated as XChaCha20-Poly1305 AAD. Key derivation uses Argon2id
//! (64 MiB, t=3, p=1, 32-byte key). Key and passphrase buffers are zeroized on drop.

use crate::t;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::{Read, Write};
use zeroize::Zeroizing;

pub const ENVELOPE_MAGIC: &[u8; 8] = b"VANTAENC";
pub const ENVELOPE_VERSION: u8 = 1;
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;
pub const HEADER_LEN: usize = ENVELOPE_MAGIC.len() + 1 + SALT_LEN + NONCE_LEN;
const AUTH_TAG_LEN: usize = 16;

pub const MIN_PASSPHRASE_CHARS: usize = 8;
pub const MAX_PASSPHRASE_CHARS: usize = 256;

const ARGON2_MEMORY_KIB: u32 = 65_536;
const ARGON2_ITERATIONS: u32 = 3;
const ARGON2_PARALLELISM: u32 = 1;
const KEY_LEN: usize = 32;

pub fn is_encrypted_envelope(bytes: &[u8]) -> bool {
    bytes.starts_with(ENVELOPE_MAGIC)
}

pub fn validate_passphrase_strength(passphrase: &str) -> Result<(), String> {
    let chars = passphrase.chars().count();
    if chars < MIN_PASSPHRASE_CHARS {
        return Err(t!(
            "backup.crypto.passphraseTooShort",
            min = MIN_PASSPHRASE_CHARS
        ));
    }
    if chars > MAX_PASSPHRASE_CHARS {
        return Err(t!(
            "backup.crypto.passphraseTooLong",
            max = MAX_PASSPHRASE_CHARS
        ));
    }
    Ok(())
}

fn derive_key(passphrase: &str, salt: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let params = Params::new(
        ARGON2_MEMORY_KIB,
        ARGON2_ITERATIONS,
        ARGON2_PARALLELISM,
        Some(KEY_LEN),
    )
    .map_err(|e| t!("backup.crypto.kdfFailed", e = e))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut())
        .map_err(|e| t!("backup.crypto.kdfFailed", e = e))?;
    Ok(key)
}

pub fn encrypt_bytes(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    if passphrase.is_empty() {
        return Err(t!("backup.crypto.passphraseRequired"));
    }

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(plaintext)
        .map_err(|e| t!("backup.crypto.compressFailed", e = e))?;
    let compressed = Zeroizing::new(
        encoder
            .finish()
            .map_err(|e| t!("backup.crypto.compressFailed", e = e))?,
    );

    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_bytes);

    let key = derive_key(passphrase, &salt)?;

    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(ENVELOPE_MAGIC);
    header.push(ENVELOPE_VERSION);
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce_bytes);

    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: compressed.as_slice(),
                aad: &header,
            },
        )
        .map_err(|_| t!("backup.crypto.encryptFailed"))?;

    let mut envelope = Vec::with_capacity(header.len() + ciphertext.len());
    envelope.extend_from_slice(&header);
    envelope.extend_from_slice(&ciphertext);
    Ok(envelope)
}

pub fn decrypt_bytes(
    envelope: &[u8],
    passphrase: &str,
    max_plaintext_bytes: usize,
) -> Result<Zeroizing<Vec<u8>>, String> {
    if passphrase.is_empty() {
        return Err(t!("backup.crypto.passphraseRequired"));
    }
    if envelope.len() < HEADER_LEN + AUTH_TAG_LEN || !is_encrypted_envelope(envelope) {
        return Err(t!("backup.crypto.invalidEnvelope"));
    }
    let version = envelope[ENVELOPE_MAGIC.len()];
    if version != ENVELOPE_VERSION {
        return Err(t!("backup.crypto.unsupportedVersion", version = version));
    }

    let header = &envelope[..HEADER_LEN];
    let salt_start = ENVELOPE_MAGIC.len() + 1;
    let salt = &envelope[salt_start..salt_start + SALT_LEN];
    let nonce_start = salt_start + SALT_LEN;
    let nonce_bytes = &envelope[nonce_start..nonce_start + NONCE_LEN];
    let ciphertext = &envelope[HEADER_LEN..];

    let key = derive_key(passphrase, salt)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let nonce = XNonce::from_slice(nonce_bytes);
    let compressed = Zeroizing::new(
        cipher
            .decrypt(
                nonce,
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map_err(|_| t!("backup.crypto.decryptFailed"))?,
    );

    let decoder = GzDecoder::new(compressed.as_slice());
    let mut plaintext = Zeroizing::new(Vec::new());
    decoder
        .take(max_plaintext_bytes as u64 + 1)
        .read_to_end(&mut plaintext)
        .map_err(|e| t!("backup.crypto.decompressFailed", e = e))?;
    if plaintext.len() > max_plaintext_bytes {
        return Err(t!("backup.crypto.decompressedTooLarge"));
    }
    Ok(plaintext)
}

pub async fn encrypt_bytes_async(
    plaintext: Zeroizing<Vec<u8>>,
    passphrase: Zeroizing<String>,
) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || encrypt_bytes(plaintext.as_slice(), &passphrase))
        .await
        .map_err(|e| t!("backup.crypto.taskFailed", e = e))?
}

pub async fn decrypt_bytes_async(
    envelope: Vec<u8>,
    passphrase: Zeroizing<String>,
    max_plaintext_bytes: usize,
) -> Result<Zeroizing<Vec<u8>>, String> {
    tokio::task::spawn_blocking(move || decrypt_bytes(&envelope, &passphrase, max_plaintext_bytes))
        .await
        .map_err(|e| t!("backup.crypto.taskFailed", e = e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_and_decrypts_round_trip() {
        let data = b"hello vanta encrypted snapshot payload!".repeat(32);
        let pass = "correct-horse-battery-staple";
        let envelope = encrypt_bytes(&data, pass).unwrap();
        assert!(is_encrypted_envelope(&envelope));
        assert_eq!(envelope[8], ENVELOPE_VERSION);
        assert_ne!(&envelope[HEADER_LEN..], &data[..]);

        let recovered = decrypt_bytes(&envelope, pass, 1024 * 1024).unwrap();
        assert_eq!(recovered.as_slice(), data);
    }

    #[test]
    fn rejects_wrong_passphrase_tampering_and_bad_version() {
        let data = br#"{"profiles":[]}"#;
        let pass = "strong-passphrase-123";
        let mut envelope = encrypt_bytes(data, pass).unwrap();

        assert!(decrypt_bytes(&envelope, "wrong-passphrase-123", 1024).is_err());

        // Tamper with ciphertext
        let last = envelope.len() - 1;
        envelope[last] ^= 0x01;
        assert!(decrypt_bytes(&envelope, pass, 1024).is_err());
        envelope[last] ^= 0x01;

        // Tamper with salt (AAD)
        envelope[ENVELOPE_MAGIC.len() + 1] ^= 0xFF;
        assert!(decrypt_bytes(&envelope, pass, 1024).is_err());
        envelope[ENVELOPE_MAGIC.len() + 1] ^= 0xFF;

        // Unsupported version
        envelope[ENVELOPE_MAGIC.len()] = 99;
        let err = decrypt_bytes(&envelope, pass, 1024).unwrap_err();
        assert!(err.contains("99"), "{err}");
    }

    #[test]
    fn enforces_decompression_limit_against_gzip_bombs() {
        let big = vec![b'A'; 4096];
        let pass = "strong-passphrase-123";
        let envelope = encrypt_bytes(&big, pass).unwrap();
        assert!(decrypt_bytes(&envelope, pass, 1024).is_err());
        assert_eq!(
            decrypt_bytes(&envelope, pass, 4096).unwrap().as_slice(),
            big
        );
    }

    #[test]
    fn validates_passphrase_length() {
        assert!(validate_passphrase_strength("short").is_err());
        assert!(validate_passphrase_strength("12345678").is_ok());
        assert!(validate_passphrase_strength(&"x".repeat(MAX_PASSPHRASE_CHARS + 1)).is_err());
    }
}
