//! In-Memory-Call-Registry und Orchestrierung der Call-Signalisierung.
//!
//! Ein „Call" hängt immer an einer `channel_id` (DMs sind Channels mit
//! `kind = "dm"`). Die Registry ist die Quelle der Wahrheit für „wer ist in
//! Call X". Sie lebt nur im Speicher: Calls sind flüchtig (konsistent mit dem
//! ebenfalls in-memory Broker), und ein Server-Neustart beendet ohnehin alle
//! WS-Verbindungen.
//!
//! Channel-Lifecycle-Events (`CallStarted`/`CallParticipantsChanged`/`CallEnded`)
//! werden **gezielt an die aktuellen Channel-Mitglieder** zugestellt (über den
//! Presence-Dienst), damit Banner und Sidebar-Icon auch dann aktualisieren, wenn
//! ein Mitglied den Channel nicht live abonniert hat — und nur Mitglieder sie
//! erhalten (Zugriffsschutz). Das DM-Klingeln (`IncomingCall`) geht zusätzlich
//! gezielt an die Gegenseite.

use std::collections::HashSet;
use std::str::FromStr;

use axum::extract::{Path, State};
use axum::Json;
use dashmap::DashMap;
use modo_protocol::rest::{CallTokenRequest, CallTokenResponse};
use modo_protocol::{CallMediaKind, ChannelId, ErrorCode, ServerMessage, UserId};
use modo_storage_sqlite::now_millis;

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::{livekit, AppState};

/// Zustand eines laufenden Calls.
pub struct CallState {
    pub participants: HashSet<UserId>,
    pub media_kind: CallMediaKind,
    pub started_at: i64,
    pub started_by: UserId,
    pub is_dm: bool,
}

/// Momentaufnahme eines laufenden Calls (für den Connect-Snapshot).
pub struct CallSnapshot {
    pub media_kind: CallMediaKind,
    pub started_by: UserId,
    pub started_at: i64,
    pub participants: Vec<UserId>,
}

/// Ergebnis eines `join` — bestimmt, welcher Broadcast gefeuert wird.
pub enum JoinOutcome {
    /// Erster Teilnehmer — Call wurde gestartet.
    Started { participants: Vec<UserId> },
    /// Weiterer Teilnehmer ist beigetreten.
    Joined { participants: Vec<UserId> },
    /// Nutzer war bereits Teilnehmer (idempotent, z. B. Token-Refresh).
    AlreadyIn { participants: Vec<UserId> },
}

/// Ergebnis eines `leave`.
pub enum LeaveOutcome {
    /// Letzter Teilnehmer ist gegangen — Call beendet.
    Ended,
    /// Teilnehmer entfernt, Call läuft weiter.
    Changed { participants: Vec<UserId> },
    /// Nutzer war nicht im Call.
    NotInCall,
}

/// Registry aller laufenden Calls, lock-frei pro Channel (`dashmap`).
#[derive(Default)]
pub struct CallRegistry {
    calls: DashMap<ChannelId, CallState>,
}

impl CallRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ob in `channel_id` gerade ein Call läuft.
    pub fn is_active(&self, channel_id: ChannelId) -> bool {
        self.calls.contains_key(&channel_id)
    }

    /// Momentaufnahme eines laufenden Calls.
    pub fn snapshot(&self, channel_id: ChannelId) -> Option<CallSnapshot> {
        self.calls.get(&channel_id).map(|c| CallSnapshot {
            media_kind: c.media_kind,
            started_by: c.started_by,
            started_at: c.started_at,
            participants: c.participants.iter().copied().collect(),
        })
    }

    /// Alle Channels mit laufendem Call (für den Connect-Snapshot-Scan).
    pub fn active_channels(&self) -> Vec<ChannelId> {
        self.calls.iter().map(|e| *e.key()).collect()
    }

    /// Fügt `user` dem Call von `channel_id` hinzu (legt ihn an, falls keiner läuft).
    pub fn join(
        &self,
        channel_id: ChannelId,
        user: UserId,
        media_kind: CallMediaKind,
        is_dm: bool,
        now: i64,
    ) -> JoinOutcome {
        let mut entry = self.calls.entry(channel_id).or_insert_with(|| CallState {
            participants: HashSet::new(),
            media_kind,
            started_at: now,
            started_by: user,
            is_dm,
        });
        let was_empty = entry.participants.is_empty();
        let newly = entry.participants.insert(user);
        let participants: Vec<UserId> = entry.participants.iter().copied().collect();
        if was_empty {
            JoinOutcome::Started { participants }
        } else if newly {
            JoinOutcome::Joined { participants }
        } else {
            JoinOutcome::AlreadyIn { participants }
        }
    }

    /// Entfernt `user` aus dem Call von `channel_id`.
    pub fn leave(&self, channel_id: ChannelId, user: UserId) -> LeaveOutcome {
        let mut ended = false;
        let outcome = {
            if let Some(mut entry) = self.calls.get_mut(&channel_id) {
                if !entry.participants.remove(&user) {
                    LeaveOutcome::NotInCall
                } else if entry.participants.is_empty() {
                    ended = true;
                    LeaveOutcome::Ended
                } else {
                    LeaveOutcome::Changed {
                        participants: entry.participants.iter().copied().collect(),
                    }
                }
            } else {
                LeaveOutcome::NotInCall
            }
        };
        if ended {
            self.calls.remove(&channel_id);
        }
        outcome
    }

    /// Entfernt `user` aus **allen** Calls (WS-Disconnect-Cleanup).
    pub fn leave_all(&self, user: UserId) -> Vec<(ChannelId, LeaveOutcome)> {
        let channels: Vec<ChannelId> = self
            .calls
            .iter()
            .filter(|e| e.value().participants.contains(&user))
            .map(|e| *e.key())
            .collect();
        channels
            .into_iter()
            .map(|cid| {
                let o = self.leave(cid, user);
                (cid, o)
            })
            .collect()
    }

    /// Beendet einen Call vollständig und liefert die bisherigen Teilnehmer
    /// (für DM-Ablehnung).
    pub fn end(&self, channel_id: ChannelId) -> Option<Vec<UserId>> {
        self.calls
            .remove(&channel_id)
            .map(|(_, st)| st.participants.into_iter().collect())
    }
}

/// Stellt `msg` an alle **aktuellen Mitglieder** von `channel_id` zu (nur die
/// online sind erhalten es; Offline-Nutzer bekommen den Stand beim nächsten
/// Connect-Snapshot). Respektiert den Zugriffsschutz: Nicht-Mitglieder erhalten
/// Call-Events nicht.
async fn notify_members(state: &AppState, channel_id: ChannelId, msg: ServerMessage) {
    if let Ok(members) = state.store.list_members(channel_id).await {
        for m in members {
            state.presence.send_to_user(m.user.id, msg.clone());
        }
    }
}

/// Verarbeitet einen Call-Beitritt: Registry-Update, Mitglieder-Broadcast und
/// (bei DM-Start) das Klingeln bei den Peers. `dm_peers` ist für Channel-Calls
/// leer.
pub async fn handle_join(
    state: &AppState,
    channel_id: ChannelId,
    user: UserId,
    media_kind: CallMediaKind,
    is_dm: bool,
    dm_peers: &[UserId],
) {
    let now = now_millis();
    let outcome = state.calls.join(channel_id, user, media_kind, is_dm, now);
    match outcome {
        JoinOutcome::Started { participants } => {
            notify_members(
                state,
                channel_id,
                ServerMessage::CallStarted {
                    channel_id,
                    media_kind,
                    started_by: user,
                    participant_count: participants.len() as u32,
                    started_at: now,
                },
            )
            .await;
            // DM: bei der Gegenseite klingeln (Channel-Calls erzeugen kein
            // IncomingCall → kein Sound).
            for &peer in dm_peers {
                state.presence.send_to_user(
                    peer,
                    ServerMessage::IncomingCall {
                        channel_id,
                        from: user,
                        media_kind,
                    },
                );
            }
        }
        JoinOutcome::Joined { participants } => {
            notify_members(
                state,
                channel_id,
                ServerMessage::CallParticipantsChanged {
                    channel_id,
                    participant_count: participants.len() as u32,
                    participants,
                },
            )
            .await;
        }
        JoinOutcome::AlreadyIn { .. } => {}
    }
    state.presence.mark_in_call(user, channel_id);
}

/// Verarbeitet das Verlassen eines Calls: Registry-Update, Mitglieder-Broadcast
/// und Presence-Busy-Flanke.
pub async fn handle_leave(state: &AppState, channel_id: ChannelId, user: UserId) {
    match state.calls.leave(channel_id, user) {
        LeaveOutcome::Ended => {
            notify_members(state, channel_id, ServerMessage::CallEnded { channel_id }).await;
        }
        LeaveOutcome::Changed { participants } => {
            notify_members(
                state,
                channel_id,
                ServerMessage::CallParticipantsChanged {
                    channel_id,
                    participant_count: participants.len() as u32,
                    participants,
                },
            )
            .await;
        }
        LeaveOutcome::NotInCall => {}
    }
    state.presence.clear_in_call(user, channel_id);
}

/// Entfernt `user` aus allen Calls (WS-Disconnect) und feuert die Broadcasts.
pub async fn handle_leave_all(state: &AppState, user: UserId) {
    for (channel_id, outcome) in state.calls.leave_all(user) {
        match outcome {
            LeaveOutcome::Ended => {
                notify_members(state, channel_id, ServerMessage::CallEnded { channel_id }).await;
            }
            LeaveOutcome::Changed { participants } => {
                notify_members(
                    state,
                    channel_id,
                    ServerMessage::CallParticipantsChanged {
                        channel_id,
                        participant_count: participants.len() as u32,
                        participants,
                    },
                )
                .await;
            }
            LeaveOutcome::NotInCall => {}
        }
        state.presence.clear_in_call(user, channel_id);
    }
}

/// Beendet einen Call durch Ablehnung der DM-Gegenseite: entfernt alle
/// Teilnehmer und benachrichtigt die Mitglieder mit `CallEnded`.
pub async fn handle_decline(state: &AppState, channel_id: ChannelId) {
    if let Some(participants) = state.calls.end(channel_id) {
        for p in &participants {
            state.presence.clear_in_call(*p, channel_id);
        }
        notify_members(state, channel_id, ServerMessage::CallEnded { channel_id }).await;
    }
}

/// `POST /api/v1/channels/{id}/call/token`
///
/// Die **autorisierte Beitritts-Aktion**: prüft Membership (Zugriffsschutz) und
/// — bei DM-Start — ob die Gegenseite bereits beschäftigt ist (sonst `409`),
/// registriert den Teilnehmer, feuert die Call-Broadcasts/das DM-Klingeln und
/// gibt zuletzt das LiveKit-Room-JWT zurück.
pub async fn channel_call_token(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(channel): Path<String>,
    Json(req): Json<CallTokenRequest>,
) -> Result<Json<CallTokenResponse>, ApiError> {
    if !state.config.calls_enabled() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "Anrufe sind auf diesem Server nicht aktiviert",
        ));
    }

    let channel_id =
        ChannelId::from_str(&channel).map_err(|_| ApiError::invalid("Ungültige Channel-ID"))?;

    // Zugriffsschutz: nur Mitglieder dürfen einen Call beitreten/starten.
    if !state.store.is_member(channel_id, auth.user.id).await? {
        return Err(ApiError::forbidden("Kein Mitglied dieses Channels"));
    }

    let ch = state
        .store
        .get_channel(channel_id)
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "Channel nicht gefunden"))?;
    let is_dm = ch.kind == "dm";

    // DM-Peers (alle Mitglieder außer man selbst) — für Klingeln & Busy-Check.
    let dm_peers: Vec<UserId> = if is_dm {
        state
            .store
            .list_members(channel_id)
            .await?
            .into_iter()
            .map(|m| m.user.id)
            .filter(|id| *id != auth.user.id)
            .collect()
    } else {
        Vec::new()
    };

    // „Nicht anrufbar": bei DM-START (noch kein laufender Call) jeden Peer prüfen.
    if is_dm && !state.calls.is_active(channel_id) {
        for &peer in &dm_peers {
            if state.presence.is_busy(peer) {
                return Err(ApiError::conflict("Der Nutzer ist bereits in einem Gespräch"));
            }
        }
    }

    // Beitritt registrieren + Broadcasts/Klingeln feuern.
    handle_join(&state, channel_id, auth.user.id, req.media_kind, is_dm, &dm_peers).await;

    // LiveKit-Room-JWT minten.
    let room = format!("call-{channel_id}");
    let identity = auth.user.id.to_string();
    let now_secs = now_millis() / 1000;
    let token = livekit::mint_token(
        &state.config,
        &room,
        &identity,
        &auth.user.username,
        now_secs,
        livekit::TOKEN_TTL_SECS,
    )?;

    Ok(Json(CallTokenResponse {
        livekit_url: state.config.livekit_url.clone().unwrap_or_default(),
        token,
        room,
    }))
}
