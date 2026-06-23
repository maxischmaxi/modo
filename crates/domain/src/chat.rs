//! Domänen-Entitäten für Channels und Nachrichten.

use modo_protocol::{ChannelId, MessageId, UserId};

use crate::entity::Millis;

#[derive(Debug, Clone)]
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub topic: Option<String>,
    pub is_private: bool,
    /// `"channel"` oder `"dm"`.
    pub kind: String,
    pub created_by: Option<UserId>,
    pub created_at: Millis,
    /// Aktuelle höchste Sequenznummer im Channel.
    pub last_seq: i64,
}

#[derive(Debug, Clone)]
pub struct NewChannel {
    pub name: String,
    pub topic: Option<String>,
    pub is_private: bool,
    pub kind: String,
    pub created_by: UserId,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub author_id: UserId,
    /// Monoton steigend pro Channel — der Client erkennt damit Lücken.
    pub seq: i64,
    pub body: String,
    pub thread_parent_id: Option<MessageId>,
    pub created_at: Millis,
    pub edited_at: Option<Millis>,
    pub reply_count: i64,
}

#[derive(Debug, Clone)]
pub struct NewMessage {
    pub channel_id: ChannelId,
    pub author_id: UserId,
    pub body: String,
    pub thread_parent_id: Option<MessageId>,
    /// Vom Client erzeugte ID für Idempotenz/optimistisches Rendern.
    pub client_msg_id: Option<String>,
}
