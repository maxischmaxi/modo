//! Krypto-Hilfen für Authentifizierung: Passwort-Hashing (argon2id) und
//! opaque Token-Erzeugung/-Hashing.
//!
//! Tokens sind hochentropische Zufallswerte; sie werden mit SHA-256 gehasht
//! gespeichert (kein argon2 nötig, da nicht erratbar). Passwörter dagegen
//! brauchen argon2id mit Salt.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};

/// Erzeugt ein neues opaques Token (256 Bit Entropie, base64url).
#[must_use]
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("OS-RNG nicht verfügbar");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// SHA-256-Hash eines Tokens (base64url) — wird in der DB gespeichert.
#[must_use]
pub fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// Hasht ein Passwort mit argon2id. **CPU-intensiv** → in `spawn_blocking`
/// aufrufen.
///
/// # Errors
/// Wenn das Hashing fehlschlägt.
pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt_bytes = [0u8; 16];
    getrandom::getrandom(&mut salt_bytes).expect("OS-RNG nicht verfügbar");
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|e| e.to_string())?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

/// Prüft ein Passwort gegen einen PHC-Hash. **CPU-intensiv** → in
/// `spawn_blocking` aufrufen.
#[must_use]
pub fn verify_password(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}
