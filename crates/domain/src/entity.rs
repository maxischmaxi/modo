//! Domänen-Entitäten (server-intern). Bewusst getrennt von den Wire-DTOs in
//! `modo-protocol`: Entitäten enthalten interne Felder wie `password_hash`, die
//! niemals serialisiert werden.

use modo_protocol::{SessionId, UserId};

/// Zeitstempel als Unix-Millisekunden (UTC).
pub type Millis = i64;

/// Ein registrierter Benutzer eines Server-Workspace.
#[derive(Debug, Clone)]
pub struct User {
    pub id: UserId,
    pub email: String,
    pub username: String,
    pub display_name: Option<String>,
    /// argon2id-PHC-String. Verlässt niemals die API-Schicht.
    pub password_hash: String,
    /// Rolle: `"member"` (Default) oder `"admin"` (erster Account per Ersteinrichtung).
    pub role: String,
    pub created_at: Millis,
    pub updated_at: Millis,
}

impl User {
    /// Ob der Nutzer Administrator ist.
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

/// Daten zum Anlegen eines Benutzers.
#[derive(Debug, Clone)]
pub struct NewUser {
    pub email: String,
    pub username: String,
    pub display_name: Option<String>,
    pub password_hash: String,
}

/// Eine Authentifizierungs-Session (server-seitiges Token-Bündel).
///
/// Es werden nur die **Hashes** der Tokens gespeichert, nie die Tokens selbst.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: SessionId,
    pub user_id: UserId,
    pub access_token_hash: String,
    pub refresh_token_hash: String,
    pub created_at: Millis,
    pub last_used_at: Millis,
    pub access_expires_at: Millis,
    pub refresh_expires_at: Millis,
    pub revoked_at: Option<Millis>,
}

impl Session {
    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }

    #[must_use]
    pub fn access_valid_at(&self, now: Millis) -> bool {
        !self.is_revoked() && now < self.access_expires_at
    }

    #[must_use]
    pub fn refresh_valid_at(&self, now: Millis) -> bool {
        !self.is_revoked() && now < self.refresh_expires_at
    }
}

/// Daten zum Anlegen einer Session.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub user_id: UserId,
    pub access_token_hash: String,
    pub refresh_token_hash: String,
    pub access_expires_at: Millis,
    pub refresh_expires_at: Millis,
}

/// Server-weite Einstellungen, einmalig bei der Ersteinrichtung gesetzt.
///
/// Die Existenz dieses Datensatzes markiert die abgeschlossene Einrichtung.
#[derive(Debug, Clone)]
pub struct ServerSettings {
    pub server_name: String,
    pub registration_open: bool,
    pub setup_completed_at: Millis,
}

/// Daten zum Anlegen der Server-Einstellungen (Ersteinrichtung).
#[derive(Debug, Clone)]
pub struct NewServerSettings {
    pub server_name: String,
    pub registration_open: bool,
}
