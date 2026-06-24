//! Abbildung von Domänen-Entitäten auf Wire-DTOs.

use modo_domain::{Channel, ChannelMember, Message, User};
use modo_protocol::{ChannelDto, ChannelKind, ChannelMemberDto, MessageDto, UserDto, UserRole};

/// Bildet die Domänen-`User` (enthält `password_hash`) auf das öffentliche DTO ab.
pub fn user_dto(u: &User) -> UserDto {
    UserDto {
        id: u.id,
        username: u.username.clone(),
        display_name: u.display_name.clone(),
        avatar_file_id: None,
        role: if u.is_admin() {
            UserRole::Admin
        } else {
            UserRole::Member
        },
    }
}

pub fn channel_dto(c: &Channel) -> ChannelDto {
    ChannelDto {
        id: c.id,
        name: c.name.clone(),
        topic: c.topic.clone(),
        kind: if c.kind == "dm" {
            ChannelKind::Dm
        } else {
            ChannelKind::Channel
        },
        is_private: c.is_private,
        created_at: c.created_at,
    }
}

pub fn member_dto(m: &ChannelMember) -> ChannelMemberDto {
    ChannelMemberDto {
        user: user_dto(&m.user),
        role: m.role.clone(),
    }
}

pub fn message_dto(m: &Message, author_name: Option<String>) -> MessageDto {
    MessageDto {
        id: m.id,
        channel_id: m.channel_id,
        author_id: m.author_id,
        author_name,
        body: m.body.clone(),
        thread_parent_id: m.thread_parent_id,
        created_at: m.created_at,
        edited_at: m.edited_at,
        reply_count: m.reply_count.max(0) as u32,
        // Reaktionen/Anhänge ab M6.
        reactions: Vec::new(),
        attachments: Vec::new(),
    }
}
