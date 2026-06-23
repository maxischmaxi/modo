//! Domänen-Fehler, unabhängig vom konkreten Speicher-Backend.

use modo_protocol::ErrorCode;

#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("nicht gefunden")]
    NotFound,
    /// Eindeutigkeitsverletzung o. Ä. (z. B. Email/Benutzername vergeben).
    #[error("konflikt: {0}")]
    Conflict(String),
    /// Fehler aus der Speicherschicht.
    #[error("speicherfehler: {0}")]
    Backend(String),
}

impl DomainError {
    /// Abbildung auf einen Wire-Fehlercode für die API-Schicht.
    #[must_use]
    pub fn code(&self) -> ErrorCode {
        match self {
            DomainError::NotFound => ErrorCode::NotFound,
            DomainError::Conflict(_) => ErrorCode::Conflict,
            DomainError::Backend(_) => ErrorCode::Internal,
        }
    }
}
