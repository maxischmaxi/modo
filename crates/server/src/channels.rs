//! REST-Handler für Channels und Nachrichtenverlauf.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use modo_domain::{Message, NewChannel};
use modo_protocol::rest::{CreateChannelRequest, MessagePage};
use modo_protocol::{ChannelDto, ChannelId, ErrorCode, MessageId, UserId};
use modo_storage_sqlite::now_millis;
use serde::Deserialize;

use crate::dto::{channel_dto, message_dto};
use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::AppState;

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
            is_private: false, // M2: nur öffentliche Channels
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

/// `GET /api/v1/channels`
pub async fn list_channels(
    State(state): State<AppState>,
    _auth: AuthUser,
) -> Result<Json<Vec<ChannelDto>>, ApiError> {
    let channels = state.store.list_public_channels().await?;
    Ok(Json(channels.iter().map(channel_dto).collect()))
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
