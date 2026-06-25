//! # modo-protocol
//!
//! Geteilte Wire-Typen für den modo-Server und alle Clients. Diese Crate hat
//! **keine** DB-, Framework- oder IO-Abhängigkeiten — nur `serde` und `uuid` —,
//! sodass Server und Client dieselben Typen verwenden und Änderungen auf beiden
//! Seiten zur Compile-Zeit aufbrechen.

pub mod dto;
pub mod error;
pub mod ids;
pub mod message;
pub mod rest;

pub use dto::{
    AttachmentDto, CallMediaKind, ChannelDto, ChannelKind, ChannelMemberDto, MessageDto, Millis,
    PresenceStatus, ReactionDto, UserDto, UserRole,
};
pub use error::ErrorCode;
pub use ids::{AttachmentId, ChannelId, MessageId, SessionId, UserId};
pub use message::{ClientMessage, ServerMessage};

/// Aktuelle Protokoll-Version. Wird im URL-Pfad (`/api/v1`) und im
/// [`ServerMessage::Hello`] kommuniziert.
pub const PROTOCOL_VERSION: u16 = 1;

/// Basis-Pfad-Präfix aller versionierten Endpunkte.
pub const API_BASE: &str = "/api/v1";

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn roundtrip_client(msg: &ClientMessage) {
        let json = serde_json::to_string(msg).expect("serialize");
        let back: ClientMessage = serde_json::from_str(&json).expect("deserialize");
        // Re-serialisieren muss byte-identisch sein (struktureller Round-Trip).
        let json2 = serde_json::to_string(&back).expect("re-serialize");
        assert_eq!(json, json2, "client round-trip mismatch: {json}");
    }

    fn roundtrip_server(msg: &ServerMessage) {
        let json = serde_json::to_string(msg).expect("serialize");
        let back: ServerMessage = serde_json::from_str(&json).expect("deserialize");
        let json2 = serde_json::to_string(&back).expect("re-serialize");
        assert_eq!(json, json2, "server round-trip mismatch: {json}");
    }

    #[test]
    fn client_messages_roundtrip() {
        roundtrip_client(&ClientMessage::Ping);
        roundtrip_client(&ClientMessage::Subscribe {
            channel_ids: vec![ChannelId::generate(), ChannelId::generate()],
        });
        roundtrip_client(&ClientMessage::SendMessage {
            client_msg_id: Uuid::now_v7(),
            channel_id: ChannelId::generate(),
            body: "Hallo Welt — ümläüte & emoji 🎉".to_string(),
            thread_parent_id: Some(MessageId::generate()),
            attachment_ids: vec![AttachmentId::generate()],
        });
        roundtrip_client(&ClientMessage::AddReaction {
            message_id: MessageId::generate(),
            emoji: "👍".to_string(),
        });
        roundtrip_client(&ClientMessage::LeaveCall {
            channel_id: ChannelId::generate(),
        });
        roundtrip_client(&ClientMessage::DeclineCall {
            channel_id: ChannelId::generate(),
        });
    }

    #[test]
    fn server_messages_roundtrip() {
        roundtrip_server(&ServerMessage::Pong);
        roundtrip_server(&ServerMessage::Hello {
            user_id: UserId::generate(),
            protocol_version: PROTOCOL_VERSION,
            server_time: 1_700_000_000_000,
        });
        roundtrip_server(&ServerMessage::Error {
            code: ErrorCode::UnknownType,
            message: "unbekannter Typ".to_string(),
            ref_client_msg_id: None,
        });
        roundtrip_server(&ServerMessage::PresenceChanged {
            user_id: UserId::generate(),
            status: PresenceStatus::Online,
            last_active: 1_700_000_000_000,
            in_call: true,
        });
        roundtrip_server(&ServerMessage::CallStarted {
            channel_id: ChannelId::generate(),
            media_kind: CallMediaKind::Video,
            started_by: UserId::generate(),
            participant_count: 1,
            started_at: 1_700_000_000_000,
        });
        roundtrip_server(&ServerMessage::CallParticipantsChanged {
            channel_id: ChannelId::generate(),
            participant_count: 2,
            participants: vec![UserId::generate(), UserId::generate()],
        });
        roundtrip_server(&ServerMessage::CallEnded {
            channel_id: ChannelId::generate(),
        });
        roundtrip_server(&ServerMessage::IncomingCall {
            channel_id: ChannelId::generate(),
            from: UserId::generate(),
            media_kind: CallMediaKind::Audio,
        });
    }

    #[test]
    fn tag_format_is_adjacent() {
        let json = serde_json::to_string(&ClientMessage::Ping).unwrap();
        assert_eq!(json, r#"{"type":"Ping"}"#);

        let json = serde_json::to_string(&ClientMessage::DeleteMessage {
            message_id: MessageId::from_uuid(Uuid::nil()),
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"type":"DeleteMessage","data":{"message_id":"00000000-0000-0000-0000-000000000000"}}"#
        );
    }

    #[test]
    fn unknown_type_is_rejected_gracefully() {
        // Vorwärtskompatibilität wird auf der Anwendungsschicht behandelt; hier
        // verifizieren wir nur, dass unbekannte Typen einen Deserialisierungs-
        // fehler (kein Panic) ergeben.
        let res: Result<ClientMessage, _> =
            serde_json::from_str(r#"{"type":"FromTheFuture","data":{}}"#);
        assert!(res.is_err());
    }

    #[test]
    fn ids_are_chronologically_ordered() {
        // UUID v7 ist zeitlich sortierbar → spätere ID > frühere ID.
        let a = MessageId::generate();
        let b = MessageId::generate();
        assert!(b >= a, "v7 IDs sollten monoton steigen");
    }
}
