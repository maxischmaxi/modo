//! WebSocket-Endpunkt für Echtzeit-Chat.
//!
//! Pro Verbindung gibt es einen Writer-Task (serialisiert alle ausgehenden
//! Nachrichten in einen einzigen Socket-Sink) und pro abonniertem Channel einen
//! Forwarder-Task, der Broker-Events in die Outgoing-Queue speist. Dadurch
//! blockiert ein langsamer Client keine anderen.

use std::collections::HashMap;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use modo_domain::{DomainError, NewMessage, User};
use modo_protocol::{ChannelId, ClientMessage, ErrorCode, ServerMessage, PROTOCOL_VERSION};
use modo_storage_sqlite::now_millis;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::calls;
use crate::dto::message_dto;
use crate::error::ApiError;
use crate::extract::authenticate_access;
use crate::AppState;

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    /// Access-Token (Browser können beim WS-Upgrade keine Header setzen).
    pub token: Option<String>,
}

/// `GET /api/v1/ws?token=<access_token>`
pub async fn ws_handler(
    State(state): State<AppState>,
    Query(q): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let token = q
        .token
        .ok_or_else(|| ApiError::unauthorized("token-Query-Parameter fehlt"))?;
    let (user, _session) = authenticate_access(&state, &token).await?;
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state, user)))
}

type Outgoing = mpsc::UnboundedSender<ServerMessage>;

async fn handle_socket(socket: WebSocket, state: AppState, user: User) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMessage>();

    // Writer-Task.
    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(json) = serde_json::to_string(&msg) else {
                continue;
            };
            if sink.send(Message::Text(json.into())).await.is_err() {
                break;
            }
        }
    });

    let _ = tx.send(ServerMessage::Hello {
        user_id: user.id,
        protocol_version: PROTOCOL_VERSION,
        server_time: now_millis(),
    });

    // Presence: Connection registrieren (broadcastet ggf. Online und schickt der
    // neuen Connection den Snapshot aller anderen Online-/Busy-Nutzer).
    let conn_id = state.presence.next_conn_id();
    state.presence.connect(user.id, conn_id, tx.clone());

    // Snapshot laufender Calls in Channels, in denen der Nutzer Mitglied ist
    // (Zugriffsschutz) — damit Banner/Sidebar-Icon sofort stimmen.
    for cid in state.calls.active_channels() {
        if let Ok(true) = state.store.is_member(cid, user.id).await {
            if let Some(snap) = state.calls.snapshot(cid) {
                let _ = tx.send(ServerMessage::CallStarted {
                    channel_id: cid,
                    media_kind: snap.media_kind,
                    started_by: snap.started_by,
                    participant_count: snap.participants.len() as u32,
                    started_at: snap.started_at,
                });
            }
        }
    }

    let mut subscriptions: HashMap<ChannelId, JoinHandle<()>> = HashMap::new();

    while let Some(Ok(message)) = stream.next().await {
        match message {
            Message::Text(text) => match serde_json::from_str::<ClientMessage>(text.as_str()) {
                Ok(client_msg) => {
                    handle_client_message(client_msg, &state, &user, &tx, &mut subscriptions).await;
                }
                Err(_) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::InvalidPayload,
                        message: "Nachricht konnte nicht geparst werden".into(),
                        ref_client_msg_id: None,
                    });
                }
            },
            Message::Close(_) => break,
            _ => {}
        }
    }

    // Aufräumen.
    // Den Nutzer aus allen Calls entfernen (feuert CallEnded/ParticipantsChanged
    // an die Mitglieder), dann die Connection aus der Presence abmelden.
    calls::handle_leave_all(&state, user.id).await;
    state.presence.disconnect(user.id, conn_id);
    for (_, handle) in subscriptions {
        handle.abort();
    }
    writer.abort();
}

async fn handle_client_message(
    msg: ClientMessage,
    state: &AppState,
    user: &User,
    tx: &Outgoing,
    subscriptions: &mut HashMap<ChannelId, JoinHandle<()>>,
) {
    match msg {
        ClientMessage::Ping => {
            let _ = tx.send(ServerMessage::Pong);
        }

        ClientMessage::Subscribe { channel_ids } => {
            for cid in channel_ids {
                if subscriptions.contains_key(&cid) {
                    continue;
                }
                let mut receiver = state.broker.subscribe(cid);
                let forward_tx = tx.clone();
                let handle = tokio::spawn(async move {
                    loop {
                        match receiver.recv().await {
                            Ok(event) => {
                                if forward_tx.send(event).is_err() {
                                    break;
                                }
                            }
                            Err(RecvError::Lagged(_)) => continue,
                            Err(RecvError::Closed) => break,
                        }
                    }
                });
                subscriptions.insert(cid, handle);
            }
        }

        ClientMessage::Unsubscribe { channel_ids } => {
            for cid in channel_ids {
                if let Some(handle) = subscriptions.remove(&cid) {
                    handle.abort();
                }
            }
        }

        ClientMessage::SendMessage {
            client_msg_id,
            channel_id,
            body,
            thread_parent_id,
            attachment_ids: _,
        } => {
            if body.trim().is_empty() {
                let _ = tx.send(ServerMessage::Error {
                    code: ErrorCode::InvalidPayload,
                    message: "Leere Nachricht".into(),
                    ref_client_msg_id: Some(client_msg_id),
                });
                return;
            }

            let result = state
                .store
                .insert_message(NewMessage {
                    channel_id,
                    author_id: user.id,
                    body,
                    thread_parent_id,
                    client_msg_id: Some(client_msg_id.to_string()),
                })
                .await;

            match result {
                Ok(message) => {
                    let seq = message.seq.max(0) as u64;
                    let dto = message_dto(&message, Some(user.username.clone()));
                    let _ = tx.send(ServerMessage::Ack {
                        client_msg_id,
                        message_id: message.id,
                        seq,
                    });
                    state.broker.publish(
                        channel_id,
                        ServerMessage::MessageCreated { message: dto, seq },
                    );
                }
                Err(DomainError::NotFound) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::NotFound,
                        message: "Channel nicht gefunden".into(),
                        ref_client_msg_id: Some(client_msg_id),
                    });
                }
                Err(DomainError::Conflict(_)) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::Conflict,
                        message: "Nachricht bereits gesendet".into(),
                        ref_client_msg_id: Some(client_msg_id),
                    });
                }
                Err(_) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::Internal,
                        message: "interner Fehler".into(),
                        ref_client_msg_id: Some(client_msg_id),
                    });
                }
            }
        }

        ClientMessage::Typing {
            channel_id,
            thread_parent_id,
        } => {
            state.broker.publish(
                channel_id,
                ServerMessage::TypingStarted {
                    channel_id,
                    user_id: user.id,
                    thread_parent_id,
                },
            );
        }

        ClientMessage::EditMessage { message_id, body } => {
            if body.trim().is_empty() {
                let _ = tx.send(ServerMessage::Error {
                    code: ErrorCode::InvalidPayload,
                    message: "Leere Nachricht".into(),
                    ref_client_msg_id: None,
                });
                return;
            }
            match state
                .store
                .edit_message(message_id, user.id, &body, now_millis())
                .await
            {
                Ok(msg) => {
                    state.broker.publish(
                        msg.channel_id,
                        ServerMessage::MessageUpdated {
                            message_id: msg.id,
                            channel_id: msg.channel_id,
                            body: msg.body,
                            edited_at: msg.edited_at.unwrap_or_else(now_millis),
                        },
                    );
                }
                Err(DomainError::NotFound) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::NotFound,
                        message: "Nachricht nicht gefunden oder keine Berechtigung".into(),
                        ref_client_msg_id: None,
                    });
                }
                Err(_) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::Internal,
                        message: "interner Fehler".into(),
                        ref_client_msg_id: None,
                    });
                }
            }
        }

        ClientMessage::DeleteMessage { message_id } => {
            match state
                .store
                .delete_message(message_id, user.id, now_millis())
                .await
            {
                Ok(channel_id) => {
                    state.broker.publish(
                        channel_id,
                        ServerMessage::MessageDeleted {
                            message_id,
                            channel_id,
                        },
                    );
                }
                Err(DomainError::NotFound) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::NotFound,
                        message: "Nachricht nicht gefunden oder keine Berechtigung".into(),
                        ref_client_msg_id: None,
                    });
                }
                Err(_) => {
                    let _ = tx.send(ServerMessage::Error {
                        code: ErrorCode::Internal,
                        message: "interner Fehler".into(),
                        ref_client_msg_id: None,
                    });
                }
            }
        }

        ClientMessage::LeaveCall { channel_id } => {
            calls::handle_leave(state, channel_id, user.id).await;
        }

        ClientMessage::DeclineCall { channel_id } => {
            calls::handle_decline(state, channel_id).await;
        }

        ClientMessage::Authenticate { .. } => { /* bereits beim Upgrade authentifiziert */ }

        // Edit/Delete/Reactions/MarkRead folgen ab M6.
        _ => {
            let _ = tx.send(ServerMessage::Error {
                code: ErrorCode::InvalidPayload,
                message: "in dieser Version noch nicht unterstützt".into(),
                ref_client_msg_id: None,
            });
        }
    }
}
