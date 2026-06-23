//! Netzwerk-Engine (läuft im dedizierten tokio-Thread).

use crossbeam_channel::Sender;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use uuid::Uuid;

use modo_protocol::rest::{LoginRequest, MessagePage, TokenResponse};
use modo_protocol::{ChannelDto, ChannelId, ClientMessage, ServerMessage};

use crate::{Command, CoreEvent};

fn to_string(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Leitet einen base-URL (http/https) in den passenden WebSocket-URL um.
fn ws_url(base: &str, token: &str) -> String {
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{base}")
    };
    format!("{ws_base}/api/v1/ws?token={token}")
}

/// Eine aktive Server-Verbindung.
struct Connection {
    http: reqwest::Client,
    base: String,
    token: String,
    ws_tx: UnboundedSender<ClientMessage>,
}

impl Connection {
    async fn list_channels(&self) -> Result<Vec<ChannelDto>, String> {
        self.http
            .get(format!("{}/api/v1/channels", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(to_string)?
            .error_for_status()
            .map_err(to_string)?
            .json::<Vec<ChannelDto>>()
            .await
            .map_err(to_string)
    }

    async fn history(&self, channel_id: ChannelId) -> Result<MessagePage, String> {
        self.http
            .get(format!(
                "{}/api/v1/channels/{channel_id}/messages",
                self.base
            ))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(to_string)?
            .error_for_status()
            .map_err(to_string)?
            .json::<MessagePage>()
            .await
            .map_err(to_string)
    }

    fn subscribe(&self, channel_id: ChannelId) {
        let _ = self.ws_tx.send(ClientMessage::Subscribe {
            channel_ids: vec![channel_id],
        });
    }

    fn send_message(&self, channel_id: ChannelId, body: String) {
        let _ = self.ws_tx.send(ClientMessage::SendMessage {
            client_msg_id: Uuid::now_v7(),
            channel_id,
            body,
            thread_parent_id: None,
            attachment_ids: Vec::new(),
        });
    }
}

/// Loggt sich per REST ein und öffnet die WebSocket-Verbindung.
///
/// `recon_tx`/`generation`: Wenn der Reader-Task das Ende der Verbindung
/// erkennt, meldet er seine `generation` zurück — der Loop entscheidet dann, ob
/// reconnectet wird (nur wenn es die *aktuelle* Verbindung war).
async fn connect(
    base_url: &str,
    login: &str,
    password: &str,
    event_tx: Sender<CoreEvent>,
    recon_tx: UnboundedSender<u64>,
    generation: u64,
) -> Result<(Connection, modo_protocol::UserDto), String> {
    let base = base_url.trim_end_matches('/').to_string();
    let http = reqwest::Client::new();

    let resp = http
        .post(format!("{base}/api/v1/auth/login"))
        .json(&LoginRequest {
            login: login.to_string(),
            password: password.to_string(),
        })
        .send()
        .await
        .map_err(to_string)?;

    if !resp.status().is_success() {
        return Err(format!("Anmeldung fehlgeschlagen (HTTP {})", resp.status()));
    }
    let tokens: TokenResponse = resp.json().await.map_err(to_string)?;

    // WebSocket öffnen.
    let url = ws_url(&base, &tokens.access_token);
    let (ws_stream, _) = connect_async(url.as_str())
        .await
        .map_err(|e| format!("WebSocket-Verbindung fehlgeschlagen: {e}"))?;
    let (mut sink, mut stream) = ws_stream.split();

    let (ws_tx, mut ws_rx) = mpsc::unbounded_channel::<ClientMessage>();

    // Writer-Task.
    tokio::spawn(async move {
        while let Some(msg) = ws_rx.recv().await {
            let Ok(json) = serde_json::to_string(&msg) else {
                continue;
            };
            if sink.send(WsMessage::Text(json.into())).await.is_err() {
                break;
            }
        }
    });

    // Reader-Task: Server-Events → CoreEvents.
    let reader_tx = event_tx;
    tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            if let WsMessage::Text(text) = msg {
                if let Ok(server_msg) = serde_json::from_str::<ServerMessage>(text.as_str()) {
                    forward(server_msg, &reader_tx);
                }
            }
        }
        let _ = reader_tx.send(CoreEvent::Disconnected);
        // Reconnect anstoßen (Loop ignoriert veraltete Generationen).
        let _ = recon_tx.send(generation);
    });

    let conn = Connection {
        http,
        base,
        token: tokens.access_token,
        ws_tx,
    };
    Ok((conn, tokens.user))
}

/// Übersetzt ein eingehendes [`ServerMessage`] in ein [`CoreEvent`].
fn forward(msg: ServerMessage, event_tx: &Sender<CoreEvent>) {
    let event = match msg {
        ServerMessage::MessageCreated { message, .. } => CoreEvent::MessageCreated(message),
        ServerMessage::MessageUpdated {
            message_id,
            channel_id,
            body,
            edited_at,
        } => CoreEvent::MessageUpdated {
            message_id,
            channel_id,
            body,
            edited_at,
        },
        ServerMessage::MessageDeleted {
            message_id,
            channel_id,
        } => CoreEvent::MessageDeleted {
            message_id,
            channel_id,
        },
        ServerMessage::Error { message, .. } => CoreEvent::Error(message),
        // Hello/Ack/Pong/Typing/Presence/… werden in M4 (noch) nicht verarbeitet.
        _ => return,
    };
    let _ = event_tx.send(event);
}

/// Maximale Reconnect-Versuche, bevor aufgegeben wird.
const RECONNECT_ATTEMPTS: u32 = 5;

/// Haupt-Loop des Netzwerk-Threads.
pub async fn run(mut cmd_rx: UnboundedReceiver<Command>, event_tx: Sender<CoreEvent>) {
    let (recon_tx, mut recon_rx) = mpsc::unbounded_channel::<u64>();
    let mut conn: Option<Connection> = None;
    let mut last: Option<(String, String, String)> = None;
    let mut generation: u64 = 0;

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    Command::Connect { base_url, login, password } => {
                        last = Some((base_url.clone(), login.clone(), password.clone()));
                        generation += 1;
                        let _ = event_tx.send(CoreEvent::Connecting);
                        match connect(&base_url, &login, &password, event_tx.clone(), recon_tx.clone(), generation).await {
                            Ok((c, user)) => {
                                conn = Some(c);
                                let _ = event_tx.send(CoreEvent::Connected { user });
                            }
                            Err(error) => {
                                conn = None;
                                let _ = event_tx.send(CoreEvent::ConnectFailed { error });
                            }
                        }
                    }
                    Command::LoadChannels => {
                        if let Some(c) = &conn {
                            match c.list_channels().await {
                                Ok(channels) => { let _ = event_tx.send(CoreEvent::Channels(channels)); }
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::OpenChannel(channel_id) => {
                        if let Some(c) = &conn {
                            match c.history(channel_id).await {
                                Ok(page) => {
                                    let _ = event_tx.send(CoreEvent::History { channel_id, messages: page.messages });
                                }
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                            c.subscribe(channel_id);
                        }
                    }
                    Command::SendMessage { channel_id, body } => {
                        if let Some(c) = &conn {
                            c.send_message(channel_id, body);
                        }
                    }
                    Command::Shutdown => break,
                }
            }

            Some(gen) = recon_rx.recv() => {
                // Nur reconnecten, wenn die *aktuelle* Verbindung abgebrochen ist.
                if gen != generation {
                    continue;
                }
                conn = None;
                let Some((base, login, password)) = last.clone() else { continue };

                let mut delay = 1u64;
                for attempt in 1..=RECONNECT_ATTEMPTS {
                    let _ = event_tx.send(CoreEvent::Connecting);
                    generation += 1;
                    match connect(&base, &login, &password, event_tx.clone(), recon_tx.clone(), generation).await {
                        Ok((c, user)) => {
                            conn = Some(c);
                            let _ = event_tx.send(CoreEvent::Connected { user });
                            break;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::Error(format!(
                                "Reconnect {attempt}/{RECONNECT_ATTEMPTS} fehlgeschlagen: {e}"
                            )));
                            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                            delay = (delay * 2).min(16);
                        }
                    }
                }
            }
        }
    }
}
