//! Echtzeit-WebSocket-Protokoll: [`ClientMessage`] (Client → Server) und
//! [`ServerMessage`] (Server → Client).
//!
//! Wire-Format: jede WS-Textframe ist genau ein als JSON serialisiertes
//! `ClientMessage`/`ServerMessage`, adjacently tagged:
//! `{"type": "SendMessage", "data": { ... }}`. Unit-Varianten ohne Daten
//! serialisieren als `{"type": "Ping"}`.
//!
//! Die Protokoll-Version wird über den URL-Pfad (`/api/v1/ws`) und das
//! [`ServerMessage::Hello`]-Feld `protocol_version` ausgehandelt — nicht pro
//! Frame —, um serde-`flatten`-Fallstricke mit getaggten Enums zu vermeiden.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::dto::{ChannelDto, MessageDto, PresenceStatus, UserDto};
use crate::error::ErrorCode;
use crate::ids::{AttachmentId, ChannelId, MessageId, UserId};

/// Nachrichten vom Client an den Server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum ClientMessage {
    /// Authentifizierung über das Access-Token (alternativ als Query-Param
    /// beim WS-Upgrade).
    Authenticate {
        token: String,
    },

    /// Channels live abonnieren.
    Subscribe {
        channel_ids: Vec<ChannelId>,
    },

    /// Channels nicht mehr abonnieren.
    Unsubscribe {
        channel_ids: Vec<ChannelId>,
    },

    /// Eine Nachricht senden. `client_msg_id` macht das Senden idempotent und
    /// erlaubt optimistisches Rendern im Client ohne Duplikate.
    SendMessage {
        client_msg_id: Uuid,
        channel_id: ChannelId,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_parent_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachment_ids: Vec<AttachmentId>,
    },

    EditMessage {
        message_id: MessageId,
        body: String,
    },

    DeleteMessage {
        message_id: MessageId,
    },

    AddReaction {
        message_id: MessageId,
        emoji: String,
    },

    RemoveReaction {
        message_id: MessageId,
        emoji: String,
    },

    /// Tipp-Signal (clientseitig gedrosselt).
    Typing {
        channel_id: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_parent_id: Option<MessageId>,
    },

    /// Read-Marker bis einschließlich `up_to_message_id` setzen.
    MarkRead {
        channel_id: ChannelId,
        up_to_message_id: MessageId,
    },

    /// App-Level-Keepalive.
    Ping,
}

/// Nachrichten vom Server an den Client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum ServerMessage {
    /// Erste Nachricht nach erfolgreichem Connect.
    Hello {
        user_id: UserId,
        protocol_version: u16,
        server_time: i64,
    },

    /// Bestätigung für ein `SendMessage` (verknüpft optimistische mit echter ID).
    Ack {
        client_msg_id: Uuid,
        message_id: MessageId,
        /// Monoton steigende Sequenz pro Channel → Client erkennt Lücken.
        seq: u64,
    },

    MessageCreated {
        message: MessageDto,
        seq: u64,
    },

    MessageUpdated {
        message_id: MessageId,
        channel_id: ChannelId,
        body: String,
        edited_at: i64,
    },

    MessageDeleted {
        message_id: MessageId,
        channel_id: ChannelId,
    },

    ReactionAdded {
        message_id: MessageId,
        emoji: String,
        user_id: UserId,
        count: u32,
    },

    ReactionRemoved {
        message_id: MessageId,
        emoji: String,
        user_id: UserId,
        count: u32,
    },

    TypingStarted {
        channel_id: ChannelId,
        user_id: UserId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_parent_id: Option<MessageId>,
    },

    PresenceChanged {
        user_id: UserId,
        status: PresenceStatus,
        last_active: i64,
    },

    ReadReceipt {
        channel_id: ChannelId,
        user_id: UserId,
        up_to_message_id: MessageId,
    },

    ChannelCreated {
        channel: ChannelDto,
    },

    MemberJoined {
        channel_id: ChannelId,
        user: UserDto,
    },

    /// Nicht-fataler Fehler (Verbindung bleibt bestehen).
    Error {
        code: ErrorCode,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ref_client_msg_id: Option<Uuid>,
    },

    Pong,
}
