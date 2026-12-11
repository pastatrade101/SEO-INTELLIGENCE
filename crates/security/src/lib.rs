//! Cryptographic primitives: password hashing, opaque tokens, secret
//! encryption at rest and HMAC request signatures.

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, Payload};
use chacha20poly1305::XChaCha20Poly1305;
use hmac::{Hmac, Mac};
use rand::RngCore;
use seo_core::Secret;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("password hashing failed")]
    Hash,
    #[error("encryption failed")]
    Encrypt,
    #[error("decryption failed")]
    Decrypt,
}

// ----------------------------------------------------------------- passwords

pub const MIN_PASSWORD_LEN: usize = 12;
pub const MAX_PASSWORD_LEN: usize = 256;

pub fn hash_password(password: &Secret<String>) -> Result<String, CryptoError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.expose().as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| CryptoError::Hash)
}

/// Returns false for a wrong password *or* a malformed stored hash.
pub fn verify_password(password: &Secret<String>, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.expose().as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// A valid Argon2 hash of a random password. Verifying against it costs the
/// same time as a real check, so login does not leak whether an email exists.
pub fn dummy_password_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        let random = Secret::new(generate_token("dummy"));
        hash_password(&random).unwrap_or_default()
    })
}

pub fn password_policy(password: &str) -> Result<(), &'static str> {
    let len = password.chars().count();
    if len < MIN_PASSWORD_LEN {
        return Err("password must be at least 12 characters");
    }
    if len > MAX_PASSWORD_LEN {
        return Err("password must be at most 256 characters");
    }
    Ok(())
}

// -------------------------------------------------------------------- tokens

/// 256-bit random token with a readable prefix, e.g. `ses_...`, `enr_...`.
pub fn generate_token(prefix: &str) -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// Short random identifier (not secret), e.g. an agent key id.
pub fn generate_key_id(prefix: &str) -> String {
    let mut bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("{prefix}_{}", hex::encode(bytes))
}

/// Tokens are high-entropy, so a fast hash is appropriate (no salt needed).
pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

// ---------------------------------------------------------------- encryption

/// Encrypt with XChaCha20-Poly1305. Output: 24-byte nonce || ciphertext.
/// `aad` binds the ciphertext to its context (e.g. the credential's key id), so
/// a ciphertext copied to another row fails to decrypt.
pub fn encrypt(key: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XChaCha20Poly1305::generate_nonce(&mut chacha20poly1305::aead::OsRng);
    let ct = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encrypt)?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn decrypt(key: &[u8; 32], data: &[u8], aad: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if data.len() < 24 + 16 {
        return Err(CryptoError::Decrypt);
    }
    let (nonce, ct) = data.split_at(24);
    XChaCha20Poly1305::new(key.into())
        .decrypt(nonce.into(), Payload { msg: ct, aad })
        .map_err(|_| CryptoError::Decrypt)
}

// ------------------------------------------------------------------- signing

pub fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    #[allow(clippy::expect_used)]
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(message);
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time check of a hex HMAC signature.
pub fn verify_hmac_sha256_hex(key: &[u8], message: &[u8], signature_hex: &str) -> bool {
    let Ok(provided) = hex::decode(signature_hex) else {
        return false;
    };
    #[allow(clippy::expect_used)]
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(message);
    mac.verify_slice(&provided).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let pw = Secret::new("correct horse battery".to_string());
        let h = hash_password(&pw).expect("hash");
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password(&pw, &h));
        assert!(!verify_password(&Secret::new("wrong password!".into()), &h));
        assert!(!verify_password(&pw, "not-a-hash"));
        assert!(!verify_password(&pw, dummy_password_hash()));
    }

    #[test]
    fn password_policy_limits() {
        assert!(password_policy("short").is_err());
        assert!(password_policy("twelve chars").is_ok());
        assert!(password_policy(&"x".repeat(257)).is_err());
    }

    #[test]
    fn tokens_are_unique_and_hash_stable() {
        let a = generate_token("ses");
        let b = generate_token("ses");
        assert_ne!(a, b);
        assert!(a.starts_with("ses_") && a.len() > 40);
        assert_eq!(token_hash(&a), token_hash(&a));
        assert_ne!(token_hash(&a), token_hash(&b));
    }

    #[test]
    fn encryption_round_trip_and_tamper_detection() {
        let key = [3u8; 32];
        let ct = encrypt(&key, b"agent secret", b"key-1").expect("encrypt");
        assert_eq!(
            decrypt(&key, &ct, b"key-1").expect("decrypt"),
            b"agent secret"
        );
        assert!(
            decrypt(&key, &ct, b"key-2").is_err(),
            "aad must bind context"
        );
        assert!(decrypt(&[4u8; 32], &ct, b"key-1").is_err(), "wrong key");
        let mut tampered = ct.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(decrypt(&key, &tampered, b"key-1").is_err());
        assert!(decrypt(&key, &ct[..10], b"key-1").is_err());
    }

    #[test]
    fn hmac_verify() {
        let sig = hmac_sha256_hex(b"k", b"msg");
        assert!(verify_hmac_sha256_hex(b"k", b"msg", &sig));
        assert!(!verify_hmac_sha256_hex(b"k", b"msg2", &sig));
        assert!(!verify_hmac_sha256_hex(b"k", b"msg", "zz"));
        // RFC 4231 test case 2
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }
}
