//! Sicherer Credential-Speicher hinter einem Trait.
//!
//! Auf dem Desktop nutzt die spätere `KeyringSecretStore`-Implementierung den
//! OS-Keychain (über die `keyring`-Crate). Mobile-Plattformen liefern eigene
//! Implementierungen (Android Keystore / iOS Keychain).

/// Fehler beim Zugriff auf den sicheren Speicher.
#[derive(Debug)]
pub enum SecretStoreError {
    NotFound,
    Backend(String),
}

impl std::fmt::Display for SecretStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecretStoreError::NotFound => write!(f, "secret not found"),
            SecretStoreError::Backend(m) => write!(f, "secret store backend error: {m}"),
        }
    }
}

impl std::error::Error for SecretStoreError {}

/// Schlüssel/Wert-Speicher für sensible Strings (Tokens).
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<String, SecretStoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), SecretStoreError>;
    fn delete(&self, key: &str) -> Result<(), SecretStoreError>;
}
