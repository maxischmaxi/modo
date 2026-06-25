//! Konfiguration aus Umgebungsvariablen (12-Factor), alle mit `MODO_`-Präfix.

use std::net::SocketAddr;
use std::time::Duration;

/// Server-Laufzeitkonfiguration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Adresse, auf der der HTTP/WS-Server lauscht.
    pub bind: SocketAddr,
    /// Öffentlich erreichbare Basis-URL (für Links/Uploads).
    pub public_url: String,
    /// Pfad zur SQLite-Datei.
    pub db_path: String,
    /// Datenverzeichnis (Uploads etc.; ab M5/M6 genutzt).
    pub data_dir: String,
    /// Ob offene Registrierung erlaubt ist.
    pub registration_open: bool,
    /// Lebensdauer der Access-Tokens.
    pub access_ttl: Duration,
    /// Lebensdauer der Refresh-Tokens.
    pub refresh_ttl: Duration,
    /// Öffentliche LiveKit-WS-URL (`wss://…`), die der Client zum Beitritt nutzt.
    /// `None` deaktiviert das Anruf-Feature.
    pub livekit_url: Option<String>,
    /// LiveKit-API-Key (zum Signieren der Room-Tokens).
    pub livekit_api_key: Option<String>,
    /// LiveKit-API-Secret (zum Signieren der Room-Tokens).
    pub livekit_api_secret: Option<String>,
}

impl Config {
    /// Lädt die Konfiguration aus der Umgebung mit sinnvollen Defaults.
    #[must_use]
    pub fn from_env() -> Self {
        let bind = std::env::var("MODO_BIND")
            .ok()
            .and_then(|s| s.parse::<SocketAddr>().ok())
            .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 8080)));

        let public_url =
            std::env::var("MODO_PUBLIC_URL").unwrap_or_else(|_| format!("http://{bind}"));

        let data_dir = std::env::var("MODO_DATA_DIR").unwrap_or_else(|_| "./data".to_string());
        let db_path = std::env::var("MODO_DB_PATH")
            .unwrap_or_else(|_| format!("{}/modo.sqlite", data_dir.trim_end_matches('/')));

        let registration_open = std::env::var("MODO_REGISTRATION")
            .map(|v| !v.eq_ignore_ascii_case("closed"))
            .unwrap_or(true);

        let env_opt = |key: &str| std::env::var(key).ok().filter(|s| !s.trim().is_empty());

        Self {
            bind,
            public_url,
            db_path,
            data_dir,
            registration_open,
            access_ttl: Duration::from_secs(15 * 60),
            refresh_ttl: Duration::from_secs(30 * 24 * 60 * 60),
            livekit_url: env_opt("MODO_LIVEKIT_URL"),
            livekit_api_key: env_opt("MODO_LIVEKIT_API_KEY"),
            livekit_api_secret: env_opt("MODO_LIVEKIT_API_SECRET"),
        }
    }

    /// Ob Sprach-/Video-Anrufe aktiviert sind (alle LiveKit-Parameter gesetzt).
    #[must_use]
    pub fn calls_enabled(&self) -> bool {
        self.livekit_url.is_some()
            && self.livekit_api_key.is_some()
            && self.livekit_api_secret.is_some()
    }
}
