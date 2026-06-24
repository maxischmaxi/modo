//! Persistente Liste bekannter modo-Server (URL + Anzeigename).
//!
//! Bewusst **nur** URL und Name — keine Tokens oder Anmeldedaten. Sichere
//! Geheimnisse gehören in den [`crate::SecretStore`] (Future-Work). Gespeichert
//! als `servers.json` im Konfigurationsverzeichnis der Plattform.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths::config_dir;

const FILE_NAME: &str = "servers.json";

/// Ein bekannter Server-Eintrag.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerEntry {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

fn store_path() -> PathBuf {
    config_dir().join(FILE_NAME)
}

/// Lädt die bekannten Server (neueste zuerst). Fehlt die Datei oder ist sie
/// defekt, wird eine leere Liste geliefert.
#[must_use]
pub fn load_servers() -> Vec<ServerEntry> {
    let path = store_path();
    match std::fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str(&content).unwrap_or_else(|e| {
            tracing::warn!(?path, error = %e, "servers.json nicht lesbar, ignoriere");
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

/// Fügt einen Server hinzu bzw. aktualisiert ihn und schiebt ihn an die Spitze
/// (zuletzt genutzt). Ein bereits vorhandener Name bleibt erhalten, wenn `name`
/// `None` ist.
pub fn upsert_server(url: &str, name: Option<String>) {
    let url = crate::normalize_url(url);
    if url.is_empty() {
        return;
    }
    let mut servers = load_servers();
    let existing = servers
        .iter()
        .position(|s| crate::normalize_url(&s.url) == url);
    let entry = match existing {
        Some(idx) => {
            let mut e = servers.remove(idx);
            if name.is_some() {
                e.name = name;
            }
            e.url = url;
            e
        }
        None => ServerEntry { url, name },
    };
    servers.insert(0, entry);
    save(&servers);
}

fn save(servers: &[ServerEntry]) {
    let dir = config_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(?dir, error = %e, "Konfigverzeichnis nicht anlegbar");
        return;
    }
    let path = store_path();
    match serde_json::to_string_pretty(servers) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                tracing::warn!(?path, error = %e, "servers.json nicht schreibbar");
            }
        }
        Err(e) => tracing::warn!(error = %e, "Server-Liste nicht serialisierbar"),
    }
}
