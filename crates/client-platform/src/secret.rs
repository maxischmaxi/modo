//! Sicherer Credential-Speicher hinter einem Trait.
//!
//! Auf dem Desktop nutzt [`KeyringSecretStore`] den OS-Keychain (über die
//! `keyring`-Crate). Mobile-Plattformen liefern eigene Implementierungen
//! (Android Keystore / iOS Keychain).

use keyring::{Entry, Error as KeyringError};

/// Service-Name im OS-Schlüsselbund (Sammelbegriff für alle modo-Secrets).
const KEYRING_SERVICE: &str = "modo";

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

/// [`SecretStore`] auf Basis des OS-Schlüsselbunds (`keyring`).
///
/// Linux nutzt den Secret-Service (gnome-keyring/kwallet); ist keiner verfügbar,
/// schlagen Zugriffe mit [`SecretStoreError::Backend`] fehl — der Aufrufer
/// degradiert dann auf manuelles Login, statt zu crashen.
pub struct KeyringSecretStore;

impl KeyringSecretStore {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &str) -> Result<Entry, SecretStoreError> {
        Entry::new(KEYRING_SERVICE, key).map_err(map_err)
    }
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<String, SecretStoreError> {
        Self::entry(key)?.get_password().map_err(map_err)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretStoreError> {
        Self::entry(key)?.set_password(value).map_err(map_err)
    }

    fn delete(&self, key: &str) -> Result<(), SecretStoreError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

fn map_err(e: KeyringError) -> SecretStoreError {
    match e {
        KeyringError::NoEntry => SecretStoreError::NotFound,
        other => SecretStoreError::Backend(other.to_string()),
    }
}

/// Schlüsselbund-Eintrag für den Refresh-Token eines Servers.
fn refresh_key(base_url: &str) -> String {
    format!("refresh-token:{}", crate::normalize_url(base_url))
}

/// Persistiert den Refresh-Token eines Servers im OS-Schlüsselbund. Fehler werden
/// nur geloggt — fehlt der Schlüsselbund, geht eben kein Auto-Login verloren.
pub fn save_refresh_token(base_url: &str, token: &str) {
    if let Err(e) = KeyringSecretStore::new().set(&refresh_key(base_url), token) {
        tracing::warn!(error = %e, "Refresh-Token konnte nicht gespeichert werden");
    }
}

/// Lädt den gespeicherten Refresh-Token eines Servers, falls vorhanden.
#[must_use]
pub fn load_refresh_token(base_url: &str) -> Option<String> {
    match KeyringSecretStore::new().get(&refresh_key(base_url)) {
        Ok(token) => Some(token),
        Err(SecretStoreError::NotFound) => None,
        Err(e) => {
            tracing::warn!(error = %e, "Refresh-Token konnte nicht gelesen werden");
            None
        }
    }
}

/// Entfernt den gespeicherten Refresh-Token eines Servers (Logout oder abgelaufene
/// Sitzung).
pub fn clear_refresh_token(base_url: &str) {
    if let Err(e) = KeyringSecretStore::new().delete(&refresh_key(base_url)) {
        tracing::warn!(error = %e, "Refresh-Token konnte nicht gelöscht werden");
    }
}
