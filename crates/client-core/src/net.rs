//! Netzwerk-Engine (läuft im dedizierten tokio-Thread).

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use crossbeam_channel::Sender;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use uuid::Uuid;

use modo_protocol::rest::{
    AddMemberRequest, CallTokenRequest, CallTokenResponse, CreateChannelRequest, ErrorBody,
    LoginRequest, MessagePage, RefreshRequest, ServerInfo, SetupRequest, TokenResponse,
};
use modo_protocol::{
    CallMediaKind, ChannelDto, ChannelId, ChannelMemberDto, ClientMessage, MessageId, ServerMessage,
    UserDto, UserId,
};

use crate::cache::CacheRequest;
use crate::{Command, CoreEvent};

fn to_string(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Liest einen Erfolgs-JSON-Body oder extrahiert die Klartext-Fehlermeldung des
/// Servers (`ErrorBody`) — damit z. B. „Channel-Name bereits vergeben" in der UI
/// ankommt statt eines nackten HTTP-Codes.
async fn read_json<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T, String> {
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(serde_json::from_str::<ErrorBody>(&body)
            .map(|e| e.message)
            .unwrap_or_else(|_| format!("HTTP {status}")));
    }
    resp.json::<T>().await.map_err(to_string)
}

/// Wie [`read_json`], aber für Endpunkte ohne (relevanten) Antwortkörper (204/201).
async fn read_ok(resp: reqwest::Response) -> Result<(), String> {
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(serde_json::from_str::<ErrorBody>(&body)
            .map(|e| e.message)
            .unwrap_or_else(|_| format!("HTTP {status}")));
    }
    Ok(())
}

/// Holt eine Verlaufs-Seite eines Channels (optional vor `before`). Frei (nicht an
/// [`Connection`] gebunden), damit auch die Hintergrund-Prefetch-Task sie nutzen
/// kann, ohne `conn` auszuleihen.
async fn fetch_history(
    http: &reqwest::Client,
    base: &str,
    access_token: &str,
    channel_id: ChannelId,
    before: Option<MessageId>,
) -> Result<MessagePage, String> {
    let mut req = http
        .get(format!("{base}/api/v1/channels/{channel_id}/messages"))
        .bearer_auth(access_token);
    if let Some(before) = before {
        req = req.query(&[("before", before.to_string())]);
    }
    req.send()
        .await
        .map_err(to_string)?
        .error_for_status()
        .map_err(to_string)?
        .json::<MessagePage>()
        .await
        .map_err(to_string)
}

/// Aktuelle Unix-Zeit in Millisekunden (für die Access-Token-Ablaufschätzung).
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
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

/// Eine aktive Server-Verbindung. Der Access-Token wird bei Bedarf vor REST-Calls
/// erneuert (die WebSocket bleibt davon unberührt — sie ist beim Upgrade
/// authentifiziert).
struct Connection {
    http: reqwest::Client,
    base: String,
    access_token: String,
    /// Geschätzter Ablaufzeitpunkt des Access-Tokens (Unix-ms).
    access_expires_at: i64,
    ws_tx: UnboundedSender<ClientMessage>,
}

impl Connection {
    async fn list_channels(&self) -> Result<Vec<ChannelDto>, String> {
        self.http
            .get(format!("{}/api/v1/channels", self.base))
            .bearer_auth(&self.access_token)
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
        fetch_history(&self.http, &self.base, &self.access_token, channel_id, None).await
    }

    /// Ältere Nachrichten vor `before` (Scroll-up-Pagination, serverseitig auf
    /// die Standard-Seitengröße begrenzt).
    async fn history_before(
        &self,
        channel_id: ChannelId,
        before: MessageId,
    ) -> Result<MessagePage, String> {
        fetch_history(&self.http, &self.base, &self.access_token, channel_id, Some(before)).await
    }

    async fn create_channel(
        &self,
        name: String,
        topic: Option<String>,
        is_private: bool,
    ) -> Result<ChannelDto, String> {
        let resp = self
            .http
            .post(format!("{}/api/v1/channels", self.base))
            .bearer_auth(&self.access_token)
            .json(&CreateChannelRequest {
                name,
                topic,
                is_private,
            })
            .send()
            .await
            .map_err(to_string)?;
        read_json(resp).await
    }

    async fn list_browse(&self) -> Result<Vec<ChannelDto>, String> {
        let resp = self
            .http
            .get(format!("{}/api/v1/channels/browse", self.base))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(to_string)?;
        read_json(resp).await
    }

    async fn join_channel(&self, channel_id: ChannelId) -> Result<(), String> {
        let resp = self
            .http
            .post(format!("{}/api/v1/channels/{channel_id}/join", self.base))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(to_string)?;
        read_ok(resp).await
    }

    async fn list_members(&self, channel_id: ChannelId) -> Result<Vec<ChannelMemberDto>, String> {
        let resp = self
            .http
            .get(format!("{}/api/v1/channels/{channel_id}/members", self.base))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(to_string)?;
        read_json(resp).await
    }

    async fn add_member(&self, channel_id: ChannelId, user_id: UserId) -> Result<(), String> {
        let resp = self
            .http
            .post(format!("{}/api/v1/channels/{channel_id}/members", self.base))
            .bearer_auth(&self.access_token)
            .json(&AddMemberRequest { user_id })
            .send()
            .await
            .map_err(to_string)?;
        read_ok(resp).await
    }

    async fn remove_member(&self, channel_id: ChannelId, user_id: UserId) -> Result<(), String> {
        let resp = self
            .http
            .delete(format!(
                "{}/api/v1/channels/{channel_id}/members/{user_id}",
                self.base
            ))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(to_string)?;
        read_ok(resp).await
    }

    async fn list_users(&self) -> Result<Vec<UserDto>, String> {
        let resp = self
            .http
            .get(format!("{}/api/v1/users", self.base))
            .bearer_auth(&self.access_token)
            .send()
            .await
            .map_err(to_string)?;
        read_json(resp).await
    }

    /// Holt ein LiveKit-Room-Token (zugleich die autorisierte Beitritts-Aktion:
    /// der Server prüft Membership/Busy und feuert die Call-Broadcasts).
    async fn call_token(
        &self,
        channel_id: ChannelId,
        video: bool,
    ) -> Result<CallTokenResponse, String> {
        let media_kind = if video {
            CallMediaKind::Video
        } else {
            CallMediaKind::Audio
        };
        let resp = self
            .http
            .post(format!(
                "{}/api/v1/channels/{channel_id}/call/token",
                self.base
            ))
            .bearer_auth(&self.access_token)
            .json(&CallTokenRequest { media_kind })
            .send()
            .await
            .map_err(to_string)?;
        read_json(resp).await
    }

    fn leave_call(&self, channel_id: ChannelId) {
        let _ = self.ws_tx.send(ClientMessage::LeaveCall { channel_id });
    }

    fn decline_call(&self, channel_id: ChannelId) {
        let _ = self.ws_tx.send(ClientMessage::DeclineCall { channel_id });
    }

    fn subscribe(&self, channel_id: ChannelId) {
        let _ = self.ws_tx.send(ClientMessage::Subscribe {
            channel_ids: vec![channel_id],
        });
    }

    fn send_message(&self, channel_id: ChannelId, body: String, client_msg_id: Uuid) {
        let _ = self.ws_tx.send(ClientMessage::SendMessage {
            client_msg_id,
            channel_id,
            body,
            thread_parent_id: None,
            attachment_ids: Vec::new(),
        });
    }
}

/// Der zustand der laufenden Sitzung: **alleiniger Besitzer** des aktuellen
/// Refresh-Tokens. Da Tokens bei jedem Refresh rotieren, darf es genau eine Quelle
/// der Wahrheit geben — sonst meldet sich der Client mit einem entwerteten Token an.
#[derive(Clone)]
struct SessionState {
    base: String,
    refresh_token: String,
}

/// Authentifizierungsweg, über den Tokens beschafft werden.
#[derive(Clone)]
enum Auth {
    /// Anmeldung am bestehenden Account (Passwort wird nur einmalig verwendet).
    Login { login: String, password: String },
    /// Ersteinrichtung: legt den ersten Admin an und meldet ihn direkt an.
    Setup(SetupRequest),
    /// Stille Anmeldung über einen gespeicherten/rotierten Refresh-Token.
    Refresh { refresh_token: String },
}

/// Fehler beim Token-Beschaffen. `unauthorized` unterscheidet einen endgültig
/// ungültigen Token (HTTP 401 → Sitzung verwerfen) von einem transienten Problem
/// (offline, 5xx → erneut versuchen, Token behalten).
struct ObtainError {
    message: String,
    unauthorized: bool,
}

/// Beschafft Tokens per Login, Ersteinrichtung oder Refresh. Bei Fehlern wird —
/// wenn vorhanden — die Klartext-Meldung des Servers (`ErrorBody`) verwendet.
async fn obtain_tokens(
    http: &reqwest::Client,
    base: &str,
    auth: &Auth,
) -> Result<TokenResponse, ObtainError> {
    let net_err = |e: reqwest::Error| ObtainError {
        message: e.to_string(),
        unauthorized: false,
    };

    let resp = match auth {
        Auth::Login { login, password } => http
            .post(format!("{base}/api/v1/auth/login"))
            .json(&LoginRequest {
                login: login.clone(),
                password: password.clone(),
            })
            .send()
            .await
            .map_err(net_err)?,
        Auth::Setup(req) => http
            .post(format!("{base}/api/v1/setup"))
            .json(req)
            .send()
            .await
            .map_err(net_err)?,
        Auth::Refresh { refresh_token } => http
            .post(format!("{base}/api/v1/auth/refresh"))
            .json(&RefreshRequest {
                refresh_token: refresh_token.clone(),
            })
            .send()
            .await
            .map_err(net_err)?,
    };

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let message = serde_json::from_str::<ErrorBody>(&body)
            .map(|e| e.message)
            .unwrap_or_else(|_| match auth {
                Auth::Login { .. } => format!("Anmeldung fehlgeschlagen (HTTP {status})"),
                Auth::Setup(_) => format!("Einrichtung fehlgeschlagen (HTTP {status})"),
                Auth::Refresh { .. } => {
                    format!("Sitzung konnte nicht erneuert werden (HTTP {status})")
                }
            });
        return Err(ObtainError {
            message,
            unauthorized: status == reqwest::StatusCode::UNAUTHORIZED,
        });
    }
    resp.json::<TokenResponse>().await.map_err(net_err)
}

/// Fragt den Server-Status (unauthentifiziert) ab.
async fn probe(base_url: &str) -> Result<(String, ServerInfo), String> {
    let base = base_url.trim_end_matches('/').to_string();
    let http = reqwest::Client::new();
    let resp = http
        .get(format!("{base}/api/v1/server/info"))
        .send()
        .await
        .map_err(to_string)?;
    if !resp.status().is_success() {
        return Err(format!(
            "Server-Status nicht abrufbar (HTTP {})",
            resp.status()
        ));
    }
    let info: ServerInfo = resp.json().await.map_err(to_string)?;
    Ok((base, info))
}

/// Beschafft per `auth` Tokens und öffnet die WebSocket-Verbindung. Liefert die
/// Verbindung samt der frischen Tokens zurück (für `user` + Refresh-Persistenz).
///
/// `recon_tx`/`generation`: Wenn der Reader-Task das Ende der Verbindung erkennt,
/// meldet er seine `generation` zurück — der Loop entscheidet dann, ob reconnectet
/// wird (nur wenn es die *aktuelle* Verbindung war).
async fn connect(
    base_url: &str,
    auth: &Auth,
    event_tx: Sender<CoreEvent>,
    cache_tx: Sender<CacheRequest>,
    recon_tx: UnboundedSender<u64>,
    generation: u64,
) -> Result<(Connection, TokenResponse), ObtainError> {
    let base = base_url.trim_end_matches('/').to_string();
    let http = reqwest::Client::new();

    let tokens = obtain_tokens(&http, &base, auth).await?;

    // WebSocket öffnen.
    let url = ws_url(&base, &tokens.access_token);
    let (ws_stream, _) = connect_async(url.as_str()).await.map_err(|e| ObtainError {
        message: format!("WebSocket-Verbindung fehlgeschlagen: {e}"),
        unauthorized: false,
    })?;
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

    // Reader-Task: Server-Events → Cache/CoreEvents.
    let reader_tx = event_tx;
    let reader_cache_tx = cache_tx;
    tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            if let WsMessage::Text(text) = msg {
                if let Ok(server_msg) = serde_json::from_str::<ServerMessage>(text.as_str()) {
                    forward(server_msg, &reader_tx, &reader_cache_tx);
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
        access_token: tokens.access_token.clone(),
        access_expires_at: now_ms() + tokens.expires_in * 1000,
        ws_tx,
    };
    Ok((conn, tokens))
}

/// Stellt sicher, dass der Access-Token für anstehende REST-Calls frisch ist und
/// erneuert ihn andernfalls über den Refresh-Token. Aktualisiert dabei den
/// **einzigen** Refresh-Token in `session` und meldet die Rotation zur
/// Persistenz. Die WebSocket bleibt unberührt.
async fn ensure_access(
    conn: &mut Connection,
    session: &mut SessionState,
    event_tx: &Sender<CoreEvent>,
) -> Result<(), String> {
    // 30s Puffer, damit ein gerade noch gültiger Token nicht unterwegs abläuft.
    if now_ms() < conn.access_expires_at - 30_000 {
        return Ok(());
    }
    let tokens = obtain_tokens(
        &conn.http,
        &conn.base,
        &Auth::Refresh {
            refresh_token: session.refresh_token.clone(),
        },
    )
    .await
    .map_err(|e| e.message)?;

    conn.access_token = tokens.access_token;
    conn.access_expires_at = now_ms() + tokens.expires_in * 1000;
    session.refresh_token = tokens.refresh_token.clone();
    let _ = event_tx.send(CoreEvent::SessionPersist {
        base_url: session.base.clone(),
        refresh_token: tokens.refresh_token,
    });
    Ok(())
}

/// Holt für `channel_id` ein LiveKit-Token (der Token-Endpoint ist zugleich die
/// autorisierte Beitritts-Aktion) und meldet das Ergebnis als
/// [`CoreEvent::CallTokenReady`] bzw. [`CoreEvent::CallTokenFailed`].
async fn request_call_token(
    conn: Option<&mut Connection>,
    session: Option<&mut SessionState>,
    event_tx: &Sender<CoreEvent>,
    channel_id: ChannelId,
    video: bool,
) {
    if let (Some(c), Some(s)) = (conn, session) {
        match ensure_access(c, s, event_tx).await {
            Ok(()) => match c.call_token(channel_id, video).await {
                Ok(resp) => {
                    let _ = event_tx.send(CoreEvent::CallTokenReady {
                        channel_id,
                        livekit_url: resp.livekit_url,
                        token: resp.token,
                        video,
                    });
                }
                Err(error) => {
                    let _ = event_tx.send(CoreEvent::CallTokenFailed { channel_id, error });
                }
            },
            Err(error) => {
                let _ = event_tx.send(CoreEvent::CallTokenFailed { channel_id, error });
            }
        }
    }
}

/// Baut eine Verbindung auf und leitet daraus den `SessionState` (Single-Owner des
/// Refresh-Tokens) sowie den angemeldeten Benutzer ab.
async fn establish(
    base_url: &str,
    auth: &Auth,
    event_tx: &Sender<CoreEvent>,
    cache_tx: &Sender<CacheRequest>,
    recon_tx: &UnboundedSender<u64>,
    generation: u64,
) -> Result<(Connection, SessionState, UserDto), ObtainError> {
    let (conn, tokens) = connect(
        base_url,
        auth,
        event_tx.clone(),
        cache_tx.clone(),
        recon_tx.clone(),
        generation,
    )
    .await?;
    let session = SessionState {
        base: base_url.trim_end_matches('/').to_string(),
        refresh_token: tokens.refresh_token,
    };
    Ok((conn, session, tokens.user))
}

/// Verarbeitet ein eingehendes [`ServerMessage`]. Nachrichten-Events laufen **durch
/// den Cache** (persistieren, dann emittieren — die DB bleibt autoritativ); Ack/
/// Fehler gehen direkt an die UI (kein Persistenz-Belang, betreffen optimistischen
/// Zustand).
fn forward(msg: ServerMessage, event_tx: &Sender<CoreEvent>, cache_tx: &Sender<CacheRequest>) {
    match msg {
        ServerMessage::MessageCreated { message, .. } => {
            let _ = cache_tx.send(CacheRequest::LiveMessage(message));
        }
        ServerMessage::MessageUpdated {
            message_id,
            channel_id,
            body,
            edited_at,
        } => {
            let _ = cache_tx.send(CacheRequest::EditMessage {
                message_id,
                channel_id,
                body,
                edited_at,
            });
        }
        ServerMessage::MessageDeleted {
            message_id,
            channel_id,
        } => {
            let _ = cache_tx.send(CacheRequest::DeleteMessage {
                message_id,
                channel_id,
            });
        }
        ServerMessage::Ack {
            client_msg_id,
            message_id,
            seq,
        } => {
            let _ = event_tx.send(CoreEvent::MessageAck {
                client_msg_id,
                message_id,
                seq,
            });
        }
        // Fehler mit Bezug auf eine gesendete Nachricht → gezielt an die UI, damit
        // sie die betroffene optimistische Nachricht markieren kann; sonst generisch.
        ServerMessage::Error {
            message,
            ref_client_msg_id: Some(client_msg_id),
            ..
        } => {
            let _ = event_tx.send(CoreEvent::MessageFailed {
                client_msg_id,
                error: message,
            });
        }
        ServerMessage::Error { message, .. } => {
            let _ = event_tx.send(CoreEvent::Error(message));
        }
        // --- Call-Signalisierung ---
        ServerMessage::CallStarted {
            channel_id,
            participant_count,
            ..
        }
        | ServerMessage::CallParticipantsChanged {
            channel_id,
            participant_count,
            ..
        } => {
            let _ = event_tx.send(CoreEvent::ChannelCallState {
                channel_id,
                active: true,
                participant_count,
            });
        }
        ServerMessage::CallEnded { channel_id } => {
            let _ = event_tx.send(CoreEvent::ChannelCallState {
                channel_id,
                active: false,
                participant_count: 0,
            });
        }
        ServerMessage::IncomingCall {
            channel_id,
            from,
            media_kind,
        } => {
            let _ = event_tx.send(CoreEvent::IncomingCall {
                channel_id,
                from_user_id: from,
                video: matches!(media_kind, CallMediaKind::Video),
            });
        }
        ServerMessage::PresenceChanged {
            user_id, in_call, ..
        } => {
            let _ = event_tx.send(CoreEvent::PresenceChanged { user_id, in_call });
        }
        // Hello/Pong/Typing/… werden (noch) nicht verarbeitet.
        _ => {}
    }
}

/// Maximale Reconnect-Versuche, bevor aufgegeben wird.
const RECONNECT_ATTEMPTS: u32 = 5;

/// Meldet erfolgreiche Verbindung: öffnet den lokalen Cache für diesen Server,
/// persistiert den (rotierten) Refresh-Token und schiebt das `Connected`-Event nach.
fn announce_connected(
    event_tx: &Sender<CoreEvent>,
    cache_tx: &Sender<CacheRequest>,
    session: &SessionState,
    user: UserDto,
) {
    let _ = cache_tx.send(CacheRequest::Open {
        base_url: session.base.clone(),
    });
    let _ = event_tx.send(CoreEvent::SessionPersist {
        base_url: session.base.clone(),
        refresh_token: session.refresh_token.clone(),
    });
    let _ = event_tx.send(CoreEvent::Connected { user });
}

/// Wärmt im Hintergrund die Verläufe der übergebenen Channels in den lokalen
/// Cache vor (`emit: false` → still, kein UI-Update), damit der **erste** Klick
/// auf einen Channel sofort aus dem Cache rendert statt auf das Netzwerk zu warten.
///
/// Läuft als eigene Task: pro Channel wird erst auf die Antwort gewartet, bevor der
/// nächste Request rausgeht (sequenziell, server-schonend) — die Cache-Writes
/// trickeln herein und stauen den Cache-Thread nicht. Während die Task auf I/O
/// wartet, verarbeitet die `run`-Schleife weiter Befehle (kooperativ, ein Thread).
fn spawn_prefetch(
    http: reqwest::Client,
    base: String,
    access_token: String,
    channel_ids: Vec<ChannelId>,
    cache_tx: Sender<CacheRequest>,
) {
    if channel_ids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        tracing::debug!(count = channel_ids.len(), "Prefetch der Channel-Verläufe gestartet");
        for channel_id in channel_ids {
            match fetch_history(&http, &base, &access_token, channel_id, None).await {
                Ok(page) => {
                    let _ = cache_tx.send(CacheRequest::UpsertMessages {
                        channel_id,
                        messages: page.messages,
                        emit: false,
                    });
                }
                Err(e) => {
                    tracing::debug!(%e, %channel_id, "Prefetch einer Channel-History fehlgeschlagen");
                }
            }
        }
    });
}

/// Haupt-Loop des Netzwerk-Threads.
pub async fn run(
    mut cmd_rx: UnboundedReceiver<Command>,
    event_tx: Sender<CoreEvent>,
    cache_tx: Sender<CacheRequest>,
) {
    let (recon_tx, mut recon_rx) = mpsc::unbounded_channel::<u64>();
    let mut conn: Option<Connection> = None;
    // Aktive Sitzung (Single-Owner des Refresh-Tokens). Nach dem ersten Login wird
    // ausschließlich darüber reconnectet/erneuert — das Passwort verlässt nie den RAM.
    let mut session: Option<SessionState> = None;
    let mut generation: u64 = 0;
    // Channels, deren Verlauf in diesem App-Lauf bereits vorgewärmt wurde (verhindert
    // erneutes Prefetchen bei wiederholtem `LoadChannels`, z. B. nach Join/Reconnect).
    let mut prefetched: HashSet<ChannelId> = HashSet::new();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    Command::ProbeServer { base_url } => {
                        match probe(&base_url).await {
                            Ok((base_url, info)) => {
                                let _ = event_tx.send(CoreEvent::ServerProbed {
                                    base_url,
                                    server_name: info.server_name,
                                    setup_complete: info.setup_complete,
                                    registration_open: info.registration_open,
                                });
                            }
                            Err(error) => { let _ = event_tx.send(CoreEvent::ProbeFailed { error }); }
                        }
                    }
                    Command::Connect { base_url, login, password } => {
                        let auth = Auth::Login { login, password };
                        generation += 1;
                        let _ = event_tx.send(CoreEvent::Connecting);
                        match establish(&base_url, &auth, &event_tx, &cache_tx, &recon_tx, generation).await {
                            Ok((c, s, user)) => {
                                conn = Some(c);
                                announce_connected(&event_tx, &cache_tx, &s, user);
                                session = Some(s);
                            }
                            Err(e) => {
                                conn = None;
                                session = None;
                                let _ = event_tx.send(CoreEvent::ConnectFailed { error: e.message });
                            }
                        }
                    }
                    Command::RestoreSession { base_url, refresh_token } => {
                        let auth = Auth::Refresh { refresh_token };
                        generation += 1;
                        let _ = event_tx.send(CoreEvent::Connecting);
                        match establish(&base_url, &auth, &event_tx, &cache_tx, &recon_tx, generation).await {
                            Ok((c, s, user)) => {
                                conn = Some(c);
                                announce_connected(&event_tx, &cache_tx, &s, user);
                                session = Some(s);
                            }
                            Err(e) => {
                                conn = None;
                                session = None;
                                if e.unauthorized {
                                    let _ = event_tx.send(CoreEvent::SessionInvalid { base_url });
                                } else {
                                    let _ = event_tx.send(CoreEvent::ConnectFailed { error: e.message });
                                }
                            }
                        }
                    }
                    Command::SetupServer { base_url, server_name, email, username, password, display_name, registration_open } => {
                        let setup = SetupRequest {
                            server_name, email, username, password, display_name, registration_open,
                        };
                        generation += 1;
                        let _ = event_tx.send(CoreEvent::Connecting);
                        match establish(&base_url, &Auth::Setup(setup), &event_tx, &cache_tx, &recon_tx, generation).await {
                            Ok((c, s, user)) => {
                                conn = Some(c);
                                announce_connected(&event_tx, &cache_tx, &s, user);
                                session = Some(s);
                            }
                            Err(e) => {
                                conn = None;
                                session = None;
                                let _ = event_tx.send(CoreEvent::ConnectFailed { error: e.message });
                            }
                        }
                    }
                    Command::LoadChannels => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.list_channels().await {
                                    Ok(channels) => {
                                        let _ = cache_tx.send(CacheRequest::UpsertChannels(channels.clone()));
                                        // Alle noch nicht vorgewärmten Channels still in den
                                        // Cache prefetchen → erster Klick rendert sofort.
                                        let to_prefetch: Vec<ChannelId> = channels
                                            .iter()
                                            .map(|ch| ch.id)
                                            .filter(|id| prefetched.insert(*id))
                                            .collect();
                                        spawn_prefetch(
                                            c.http.clone(),
                                            c.base.clone(),
                                            c.access_token.clone(),
                                            to_prefetch,
                                            cache_tx.clone(),
                                        );
                                        let _ = event_tx.send(CoreEvent::Channels(channels));
                                    }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::OpenChannel(channel_id) => {
                        // Cache-first wird von der UI direkt am Cache-Thread ausgelöst
                        // (siehe `ClientCore::load_channel_from_cache`); hier nur der
                        // Server-Reconcile: holen, in den Cache mergen, der emittiert weiter.
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.history(channel_id).await {
                                    Ok(page) => {
                                        let _ = cache_tx.send(CacheRequest::UpsertMessages {
                                            channel_id,
                                            messages: page.messages,
                                            emit: true,
                                        });
                                    }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                            // Live-Abo läuft über die WebSocket, unabhängig vom Access-Token.
                            c.subscribe(channel_id);
                        }
                    }
                    Command::LoadOlder { channel_id, before } => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.history_before(channel_id, before).await {
                                    Ok(page) => {
                                        // Persistieren (stiller Merge) und die ältere Seite
                                        // direkt zum Voranstellen an die UI geben.
                                        let _ = cache_tx.send(CacheRequest::UpsertMessages {
                                            channel_id,
                                            messages: page.messages.clone(),
                                            emit: false,
                                        });
                                        let _ = event_tx.send(CoreEvent::OlderMessages {
                                            channel_id,
                                            messages: page.messages,
                                            has_more: page.has_more,
                                        });
                                    }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        } else {
                            // Nicht verbunden → „loading" in der UI zurücksetzen, ohne
                            // den Verlauf als erschöpft zu markieren.
                            let _ = event_tx.send(CoreEvent::OlderMessages {
                                channel_id,
                                messages: Vec::new(),
                                has_more: true,
                            });
                        }
                    }
                    Command::SendMessage { channel_id, body, client_msg_id } => {
                        if let Some(c) = &conn {
                            c.send_message(channel_id, body, client_msg_id);
                        }
                    }
                    Command::CreateChannel { name, topic, is_private } => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.create_channel(name, topic, is_private).await {
                                    Ok(channel) => { let _ = event_tx.send(CoreEvent::ChannelCreated(channel)); }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::JoinChannel(channel_id) => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.join_channel(channel_id).await {
                                    Ok(()) => { let _ = event_tx.send(CoreEvent::JoinedChannel(channel_id)); }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::LoadBrowse => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.list_browse().await {
                                    Ok(list) => { let _ = event_tx.send(CoreEvent::BrowseChannels(list)); }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::LoadMembers(channel_id) => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.list_members(channel_id).await {
                                    Ok(members) => { let _ = event_tx.send(CoreEvent::Members { channel_id, members }); }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::AddMember { channel_id, user_id } => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.add_member(channel_id, user_id).await {
                                    Ok(()) => match c.list_members(channel_id).await {
                                        Ok(members) => { let _ = event_tx.send(CoreEvent::Members { channel_id, members }); }
                                        Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                    },
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::RemoveMember { channel_id, user_id } => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.remove_member(channel_id, user_id).await {
                                    Ok(()) => match c.list_members(channel_id).await {
                                        Ok(members) => { let _ = event_tx.send(CoreEvent::Members { channel_id, members }); }
                                        Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                    },
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::LoadUsers => {
                        if let (Some(c), Some(s)) = (conn.as_mut(), session.as_mut()) {
                            match ensure_access(c, s, &event_tx).await {
                                Ok(()) => match c.list_users().await {
                                    Ok(users) => {
                                        let _ = cache_tx.send(CacheRequest::UpsertUsers(users.clone()));
                                        let _ = event_tx.send(CoreEvent::Users(users));
                                    }
                                    Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                                },
                                Err(e) => { let _ = event_tx.send(CoreEvent::Error(e)); }
                            }
                        }
                    }
                    Command::StartCall { channel_id, video } => {
                        request_call_token(conn.as_mut(), session.as_mut(), &event_tx, channel_id, video).await;
                    }
                    Command::JoinCall { channel_id } => {
                        request_call_token(conn.as_mut(), session.as_mut(), &event_tx, channel_id, false).await;
                    }
                    Command::AcceptCall { channel_id, video } => {
                        request_call_token(conn.as_mut(), session.as_mut(), &event_tx, channel_id, video).await;
                    }
                    Command::DeclineCall { channel_id } => {
                        if let Some(c) = &conn { c.decline_call(channel_id); }
                    }
                    Command::LeaveCall { channel_id } => {
                        if let Some(c) = &conn { c.leave_call(channel_id); }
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
                let Some(s) = session.clone() else { continue };
                // Reconnect läuft über den Refresh-Token. Bei transienten Fehlern bleibt
                // der Token gültig (Server hat ihn nicht rotiert) → erneut versuchen.
                let auth = Auth::Refresh { refresh_token: s.refresh_token.clone() };

                let mut delay = 1u64;
                for attempt in 1..=RECONNECT_ATTEMPTS {
                    let _ = event_tx.send(CoreEvent::Connecting);
                    generation += 1;
                    match establish(&s.base, &auth, &event_tx, &cache_tx, &recon_tx, generation).await {
                        Ok((c, ns, user)) => {
                            conn = Some(c);
                            announce_connected(&event_tx, &cache_tx, &ns, user);
                            session = Some(ns);
                            break;
                        }
                        Err(e) if e.unauthorized => {
                            // Refresh-Token endgültig ungültig → Sitzung aufgeben.
                            session = None;
                            let _ = event_tx.send(CoreEvent::SessionInvalid { base_url: s.base.clone() });
                            break;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::Error(format!(
                                "Reconnect {attempt}/{RECONNECT_ATTEMPTS} fehlgeschlagen: {}",
                                e.message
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
