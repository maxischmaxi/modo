//! Persistente UI-Einstellungen (z. B. die gemerkte Sidebar-Breite).
//!
//! Bewusst getrennt von der Server-Liste und den Secrets: rein lokale,
//! unkritische Ansichtspräferenzen. Gespeichert als `prefs.json` im
//! Konfigurationsverzeichnis der Plattform.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths::config_dir;

const FILE_NAME: &str = "prefs.json";

/// Lokale, an die Ansicht gebundene Einstellungen. Felder sind optional, damit
/// fehlende Werte den jeweiligen App-Default verwenden (Vorwärtskompatibilität).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UiPrefs {
    /// Breite der Channel-Sidebar in logischen Pixeln (vom Nutzer gezogen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    /// Ob die Gruppe „Channels" in der Sidebar zugeklappt ist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels_collapsed: Option<bool>,
    /// Ob die Gruppe „Direktnachrichten" in der Sidebar zugeklappt ist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dms_collapsed: Option<bool>,
    /// Gewähltes Farbschema (stabiler Schlüssel, z. B. „midnight", „aurora").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_scheme: Option<String>,
    /// Farbmodus („light", „dark", „system").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_mode: Option<String>,
    /// Schriftfamilie (stabiler Schlüssel, z. B. „system", „serif").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Basis-Schriftgröße in logischen px.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_base_size: Option<f32>,
}

fn store_path() -> PathBuf {
    config_dir().join(FILE_NAME)
}

/// Lädt die gespeicherten UI-Einstellungen. Fehlt die Datei oder ist sie defekt,
/// werden Defaults geliefert.
#[must_use]
pub fn load_prefs() -> UiPrefs {
    let path = store_path();
    match std::fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str(&content).unwrap_or_else(|e| {
            tracing::warn!(?path, error = %e, "prefs.json nicht lesbar, nutze Defaults");
            UiPrefs::default()
        }),
        Err(_) => UiPrefs::default(),
    }
}

/// Schreibt die UI-Einstellungen (best effort; Fehler werden nur geloggt).
pub fn save_prefs(prefs: &UiPrefs) {
    let dir = config_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(?dir, error = %e, "Konfigverzeichnis nicht anlegbar");
        return;
    }
    let path = store_path();
    match serde_json::to_string_pretty(prefs) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                tracing::warn!(?path, error = %e, "prefs.json nicht schreibbar");
            }
        }
        Err(e) => tracing::warn!(error = %e, "UI-Einstellungen nicht serialisierbar"),
    }
}
