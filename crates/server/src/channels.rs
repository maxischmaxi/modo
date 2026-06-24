//! REST-Handler für Channels und Nachrichtenverlauf.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use modo_domain::{Message, NewChannel};
use modo_protocol::rest::{AddMemberRequest, CreateChannelRequest, MessagePage};
use modo_protocol::{ChannelDto, ChannelId, ChannelMemberDto, ErrorCode, MessageId, UserDto, UserId};
use modo_storage_sqlite::now_millis;
use serde::Deserialize;

use crate::dto::{channel_dto, member_dto, message_dto, user_dto};
use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::AppState;

/// Parst eine Channel-ID aus dem Pfad oder liefert einen 400er.
fn parse_channel_id(s: &str) -> Result<ChannelId, ApiError> {
    ChannelId::from_str(s).map_err(|_| ApiError::invalid("Ungültige Channel-ID"))
}

/// Stellt sicher, dass der anfragende Nutzer Mitglied des Channels ist
/// (Autorisierung für Mitglieder-Operationen).
async fn require_member(
    state: &AppState,
    channel_id: ChannelId,
    user_id: UserId,
) -> Result<(), ApiError> {
    if state.store.is_member(channel_id, user_id).await? {
        Ok(())
    } else {
        Err(ApiError::forbidden("Kein Mitglied dieses Channels"))
    }
}

const DEFAULT_PAGE: i64 = 50;
const MAX_PAGE: i64 = 200;

/// Löst die Anzeigenamen der Autoren einer Nachrichtenmenge auf.
async fn resolve_author_names(state: &AppState, messages: &[Message]) -> HashMap<UserId, String> {
    let ids: HashSet<UserId> = messages.iter().map(|m| m.author_id).collect();
    let mut names = HashMap::new();
    for id in ids {
        if let Ok(Some(user)) = state.store.find_by_id(id).await {
            names.insert(id, user.username);
        }
    }
    names
}

fn validate_channel_name(name: &str) -> Result<(), ApiError> {
    let len = name.chars().count();
    if !(2..=64).contains(&len)
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ApiError::invalid(
            "Channel-Name: 2–64 Zeichen, nur a–z, 0–9, - _",
        ));
    }
    Ok(())
}

/// `POST /api/v1/channels`
pub async fn create_channel(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateChannelRequest>,
) -> Result<(StatusCode, Json<ChannelDto>), ApiError> {
    validate_channel_name(&req.name)?;

    let channel = state
        .store
        .create_channel(NewChannel {
            name: req.name.trim().to_string(),
            topic: req.topic.filter(|t| !t.trim().is_empty()),
            is_private: req.is_private,
            kind: "channel".to_string(),
            created_by: auth.user.id,
        })
        .await?;

    state
        .store
        .add_member(channel.id, auth.user.id, "owner", now_millis())
        .await?;

    Ok((StatusCode::CREATED, Json(channel_dto(&channel))))
}

/// `GET /api/v1/channels` — die Channels, in denen der Nutzer Mitglied ist (Sidebar).
pub async fn list_channels(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<ChannelDto>>, ApiError> {
    let channels = state.store.list_channels_for_user(auth.user.id).await?;
    Ok(Json(channels.iter().map(channel_dto).collect()))
}

/// `GET /api/v1/channels/browse` — öffentliche Channels zum Beitreten.
pub async fn browse_channels(
    State(state): State<AppState>,
    _auth: AuthUser,
) -> Result<Json<Vec<ChannelDto>>, ApiError> {
    let channels = state.store.list_public_channels().await?;
    Ok(Json(channels.iter().map(channel_dto).collect()))
}

/// `POST /api/v1/channels/{id}/join` — einem öffentlichen Channel selbst beitreten.
pub async fn join_channel(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(channel): Path<String>,
) -> Result<StatusCode, ApiError> {
    let channel_id = parse_channel_id(&channel)?;
    let ch = state
        .store
        .get_channel(channel_id)
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "Channel nicht gefunden"))?;
    if ch.is_private {
        return Err(ApiError::forbidden(
            "Privater Channel — Beitritt nur per Einladung",
        ));
    }
    state
        .store
        .add_member(channel_id, auth.user.id, "member", now_millis())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/channels/{id}/members` — Mitglieder eines Channels.
pub async fn list_members(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(channel): Path<String>,
) -> Result<Json<Vec<ChannelMemberDto>>, ApiError> {
    let channel_id = parse_channel_id(&channel)?;
    require_member(&state, channel_id, auth.user.id).await?;
    let members = state.store.list_members(channel_id).await?;
    Ok(Json(members.iter().map(member_dto).collect()))
}

/// `POST /api/v1/channels/{id}/members` — einen Workspace-Nutzer einladen.
pub async fn add_member(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(channel): Path<String>,
    Json(req): Json<AddMemberRequest>,
) -> Result<(StatusCode, Json<ChannelMemberDto>), ApiError> {
    let channel_id = parse_channel_id(&channel)?;
    require_member(&state, channel_id, auth.user.id).await?;
    let user = state
        .store
        .find_by_id(req.user_id)
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "Nutzer nicht gefunden"))?;
    state
        .store
        .add_member(channel_id, req.user_id, "member", now_millis())
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(ChannelMemberDto {
            user: user_dto(&user),
            role: "member".to_string(),
        }),
    ))
}

/// `DELETE /api/v1/channels/{id}/members/{user_id}` — Mitglied entfernen (oder selbst verlassen).
pub async fn remove_member(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((channel, user)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let channel_id = parse_channel_id(&channel)?;
    let user_id = UserId::from_str(&user).map_err(|_| ApiError::invalid("Ungültige Nutzer-ID"))?;
    require_member(&state, channel_id, auth.user.id).await?;
    state.store.remove_member(channel_id, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/users` — alle Workspace-Nutzer (für den Mitglieder-Picker).
pub async fn list_users(
    State(state): State<AppState>,
    _auth: AuthUser,
) -> Result<Json<Vec<UserDto>>, ApiError> {
    let users = state.store.list_users().await?;
    Ok(Json(users.iter().map(user_dto).collect()))
}

#[derive(Debug, Deserialize)]
pub struct MessageQuery {
    pub before: Option<String>,
    pub limit: Option<i64>,
}

/// `GET /api/v1/channels/{id}/messages?before=<cursor>&limit=50`
pub async fn list_messages(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(channel): Path<String>,
    Query(q): Query<MessageQuery>,
) -> Result<Json<MessagePage>, ApiError> {
    let channel_id =
        ChannelId::from_str(&channel).map_err(|_| ApiError::invalid("Ungültige Channel-ID"))?;
    let before = q
        .before
        .as_deref()
        .map(MessageId::from_str)
        .transpose()
        .map_err(|_| ApiError::invalid("Ungültiger before-Cursor"))?;
    let limit = q.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);

    if state.store.get_channel(channel_id).await?.is_none() {
        return Err(ApiError::new(ErrorCode::NotFound, "Channel nicht gefunden"));
    }

    let messages = state.store.page_before(channel_id, before, limit).await?;
    let has_more = messages.len() as i64 == limit;
    // Aufsteigend sortiert → das älteste (erste) Element ist der nächste Cursor.
    let next_before = if has_more {
        messages.first().map(|m| m.id)
    } else {
        None
    };

    let names = resolve_author_names(&state, &messages).await;
    Ok(Json(MessagePage {
        messages: messages
            .iter()
            .map(|m| message_dto(m, names.get(&m.author_id).cloned()))
            .collect(),
        has_more,
        next_before,
    }))
}

/// `GET /api/v1/threads/{message_id}` — Antworten eines Threads.
pub async fn list_thread(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(message): Path<String>,
) -> Result<Json<Vec<modo_protocol::MessageDto>>, ApiError> {
    let message_id =
        MessageId::from_str(&message).map_err(|_| ApiError::invalid("Ungültige Message-ID"))?;
    let messages = state.store.get_thread(message_id, MAX_PAGE).await?;
    let names = resolve_author_names(&state, &messages).await;
    Ok(Json(
        messages
            .iter()
            .map(|m| message_dto(m, names.get(&m.author_id).cloned()))
            .collect(),
    ))
}
