//! # modo-client-platform
//!
//! Plattform-Abstraktionen für den Client hinter Traits, damit `client-core`
//! plattformunabhängig bleibt und Mobile später eigene Implementierungen
//! einsetzen kann (OS-Keystore, Clipboard, Dateipfade).

use std::path::PathBuf;

pub mod paths;
pub mod secret;

pub use secret::{SecretStore, SecretStoreError};

/// Gemeinsame Plattform-Hooks, die der Client benötigt.
pub trait Platform: Send + Sync {
    /// Sicherer Speicher für Tokens/Credentials (OS-Keychain o. Ä.).
    fn secret_store(&self) -> &dyn SecretStore;

    /// Verzeichnis für lokale Daten (Cache-DB, Konfiguration).
    fn data_dir(&self) -> PathBuf;
}
