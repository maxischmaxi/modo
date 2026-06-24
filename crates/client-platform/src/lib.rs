//! # modo-client-platform
//!
//! Plattform-Abstraktionen für den Client hinter Traits, damit `client-core`
//! plattformunabhängig bleibt und Mobile später eigene Implementierungen
//! einsetzen kann (OS-Keystore, Clipboard, Dateipfade).

use std::path::PathBuf;

pub mod paths;
pub mod prefs;
pub mod secret;
pub mod servers;

pub use prefs::{load_prefs, save_prefs, UiPrefs};
pub use secret::{
    clear_refresh_token, load_refresh_token, save_refresh_token, KeyringSecretStore, SecretStore,
    SecretStoreError,
};
pub use servers::{load_servers, upsert_server, ServerEntry};

/// Öffnet eine URL im Standard-Browser des Systems.
///
/// **Sicherheit:** URLs stammen aus fremden Nachrichten (untrusted), daher
/// streng abgesichert: nur `http`/`https`/`mailto`-Schema, und keine
/// Steuerzeichen oder Whitespace (in gültigen URLs ohnehin prozent-codiert).
/// Der Opener wird **ohne Shell-Interpreter** aufgerufen — insbesondere auf
/// Windows über `rundll32` statt `cmd /C start` (das sonst für
/// Argument-Injection über `&`/`|`/`^`/`%` anfällig wäre, „BatBadBut"). Schlägt
/// das Starten fehl, wird es still ignoriert.
pub fn open_url(url: &str) {
    let url = url.trim();
    let allowed_scheme = url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("mailto:");
    // Kein Whitespace/Steuerzeichen (verhindert Argument-Trennung/Spoofing).
    let safe_chars = !url.chars().any(|c| c.is_control() || c.is_whitespace());
    if !allowed_scheme || !safe_chars || url.len() > 4096 {
        tracing::warn!(%url, "URL abgelehnt (Schema/Zeichen)");
        return;
    }

    #[cfg(target_os = "linux")]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    // `rundll32` ruft den Protokoll-Handler direkt auf — kein Shell-Parsing.
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let result: std::io::Result<std::process::Child> =
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "kein Opener"));

    if let Err(err) = result {
        tracing::warn!(%err, %url, "URL konnte nicht geöffnet werden");
    }
}

/// Normalisiert eine Server-URL für Vergleich/Speicherung (ohne Trailing-Slash).
/// Gemeinsame Grundlage für die Server-Liste und die Token-Schlüssel, damit
/// beide denselben Server unter demselben Schlüssel führen.
#[must_use]
pub(crate) fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// Gemeinsame Plattform-Hooks, die der Client benötigt.
pub trait Platform: Send + Sync {
    /// Sicherer Speicher für Tokens/Credentials (OS-Keychain o. Ä.).
    fn secret_store(&self) -> &dyn SecretStore;

    /// Verzeichnis für lokale Daten (Cache-DB, Konfiguration).
    fn data_dir(&self) -> PathBuf;
}
