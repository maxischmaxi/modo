//! Daten-Transfer-Objekte, die über REST und WebSocket übertragen werden.
//!
//! Diese Typen sind die Wire-Repräsentation der Server-Entitäten. Sie sind
//! bewusst von den DB-Zeilen entkoppelt (denormalisiert, ohne interne Felder).

use serde::{Deserialize, Serialize};

use crate::ids::{AttachmentId, ChannelId, MessageId, UserId};

/// Zeitstempel als Unix-Millisekunden (UTC).
pub type Millis = i64;

/// Rolle eines Nutzers im Server-Workspace.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    /// Normaler Nutzer.
    #[default]
    Member,
    /// Administrator (erster, per Ersteinrichtung angelegter Account).
    Admin,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserDto {
    pub id: UserId,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_file_id: Option<AttachmentId>,
    /// Rolle des Nutzers (Default `member` für Vorwärtskompatibilität).
    #[serde(default)]
    pub role: UserRole,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Channel,
    Dm,
}

/// Art eines Anrufs: nur Audio oder mit Video. Primär informativ (steuert das
/// Banner-/Dialog-Icon); die LiveKit-Grants sind in beiden Fällen identisch —
/// Video an/aus regelt der Client lokal über seine Tracks.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CallMediaKind {
    Audio,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChannelDto {
    pub id: ChannelId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub kind: ChannelKind,
    pub is_private: bool,
    pub created_at: Millis,
}

/// Ein Mitglied eines Channels: der Nutzer plus seine **Channel-Rolle**
/// (`"owner"` | `"member"`), getrennt von der Workspace-Rolle in [`UserDto`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChannelMemberDto {
    pub user: UserDto,
    /// Rolle innerhalb des Channels: `"owner"` oder `"member"`.
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReactionDto {
    pub emoji: String,
    pub count: u32,
    /// Ob der anfragende Nutzer selbst diese Reaktion gesetzt hat.
    #[serde(default)]
    pub me: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AttachmentDto {
    pub id: AttachmentId,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessageDto {
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub author_id: UserId,
    /// Anzeigename des Autors (denormalisiert für die UI), falls auflösbar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_parent_id: Option<MessageId>,
    pub created_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<Millis>,
    #[serde(default)]
    pub reply_count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<ReactionDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentDto>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PresenceStatus {
    Online,
    Away,
    Offline,
}
