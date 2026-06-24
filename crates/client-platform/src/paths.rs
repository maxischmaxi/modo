//! Plattformkonforme Anwendungspfade.

use std::path::PathBuf;

use directories::ProjectDirs;

const QUALIFIER: &str = "com";
const ORGANIZATION: &str = "modo";
const APPLICATION: &str = "modo";

/// Datenverzeichnis der App (Cache-DB, lokale Server-Liste).
///
/// Fällt auf `./modo-data` zurück, falls die Plattform keine Standardpfade
/// liefert (z. B. exotische Umgebungen).
#[must_use]
pub fn data_dir() -> PathBuf {
    ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("modo-data"))
}

/// Konfigurationsverzeichnis der App.
#[must_use]
pub fn config_dir() -> PathBuf {
    ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("modo-config"))
}

/// Verzeichnis für die lokalen SQLite-Cache-DBs (eine Datei pro Server).
///
/// Liegt unter [`data_dir`]; der Aufrufer ist dafür verantwortlich, das
/// Verzeichnis bei Bedarf anzulegen (`std::fs::create_dir_all`).
#[must_use]
pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
}
