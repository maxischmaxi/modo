//! Maschinenlesbare Fehlercodes, die in REST-Antworten und
//! [`crate::message::ServerMessage::Error`] verwendet werden.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Kein oder ungültiges Auth-Token.
    Unauthorized,
    /// Authentifiziert, aber keine Berechtigung für die Aktion.
    Forbidden,
    /// Ressource existiert nicht.
    NotFound,
    /// Rate-Limit überschritten.
    RateLimited,
    /// Anfrage konnte nicht geparst/validiert werden.
    InvalidPayload,
    /// WebSocket-Nachrichtentyp unbekannt (Vorwärtskompatibilität:
    /// führt nicht zum Verbindungsabbruch).
    UnknownType,
    /// Hochgeladene Datei / Body zu groß.
    PayloadTooLarge,
    /// Konflikt (z. B. Benutzername/Email bereits vergeben).
    Conflict,
    /// Unerwarteter Serverfehler.
    Internal,
}

impl ErrorCode {
    /// Passender HTTP-Statuscode (für die REST-Schicht).
    #[must_use]
    pub const fn http_status(self) -> u16 {
        match self {
            ErrorCode::Unauthorized => 401,
            ErrorCode::Forbidden => 403,
            ErrorCode::NotFound => 404,
            ErrorCode::RateLimited => 429,
            ErrorCode::InvalidPayload => 400,
            ErrorCode::UnknownType => 400,
            ErrorCode::PayloadTooLarge => 413,
            ErrorCode::Conflict => 409,
            ErrorCode::Internal => 500,
        }
    }
}
