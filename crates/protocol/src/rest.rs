//! Request/Response-Typen der REST-Endpunkte unter `/api/v1`.

use serde::{Deserialize, Serialize};

use crate::dto::{AttachmentDto, CallMediaKind, MessageDto, UserDto};
use crate::ids::{MessageId, UserId};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub username: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Optionaler Invite-Token (nötig, falls Registrierung auf `invite` steht).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    /// Email oder Benutzername.
    pub login: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

/// Status eines Servers, abgefragt **vor** dem Login (unauthentifiziert) über
/// `GET /server/info`. Der Client entscheidet anhand von `setup_complete`, ob er
/// den Einrichtungs- oder den Login-Screen zeigt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Anzeigename des Servers (erst nach der Einrichtung gesetzt).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    /// Ob die Ersteinrichtung (Admin-Account) bereits abgeschlossen ist.
    pub setup_complete: bool,
    /// Ob offene Selbst-Registrierung erlaubt ist.
    pub registration_open: bool,
    /// Protokoll-Version des Servers.
    pub protocol_version: u16,
}

/// Ersteinrichtung des Servers: legt den ersten Admin-Account an und setzt die
/// Server-Einstellungen. Nur erfolgreich, solange noch nicht eingerichtet wurde.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupRequest {
    pub server_name: String,
    pub email: String,
    pub username: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Ob nach der Einrichtung offene Selbst-Registrierung erlaubt sein soll.
    pub registration_open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: String,
    /// Gültigkeitsdauer des Access-Tokens in Sekunden.
    pub expires_in: i64,
    pub user: UserDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateChannelRequest {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    #[serde(default)]
    pub is_private: bool,
}

/// Fügt einen bestehenden Workspace-Nutzer einem Channel hinzu (Einladen).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddMemberRequest {
    pub user_id: UserId,
}

/// Eine Seite Nachrichtenverlauf (rückwärts paginiert über den `before`-Cursor).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagePage {
    pub messages: Vec<MessageDto>,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_before: Option<MessageId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadResponse {
    pub attachment: AttachmentDto,
}

/// Einheitlicher REST-Fehlerkörper.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: crate::error::ErrorCode,
    pub message: String,
}

/// Anfrage für ein LiveKit-Room-Token (`POST /channels/{id}/call/token`). Der
/// Endpoint ist zugleich die autorisierte **Beitritts-Aktion**: er prüft
/// Membership + Busy, registriert den Teilnehmer und feuert die Call-Broadcasts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallTokenRequest {
    pub media_kind: CallMediaKind,
}

/// Antwort mit den Daten, die der Client zum LiveKit-Beitritt braucht.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallTokenResponse {
    /// Öffentliche LiveKit-WS-URL (wss://…), zu der der Client connectet.
    pub livekit_url: String,
    /// Kurzlebiges Room-JWT (LiveKit AccessToken).
    pub token: String,
    /// Abgeleiteter Room-Name (`call-{channel_id}`).
    pub room: String,
}
