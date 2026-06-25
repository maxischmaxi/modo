//! In-Memory-Presence: verfolgt instanzweit, welche Nutzer verbunden sind und
//! ob sie gerade in **irgendeinem** Call sind ("busy").
//!
//! Der Broker (`modo-broker`) ist channel-keyed und liefert nur an aktuelle
//! Channel-Abonnenten. Presence braucht zwei Dinge, die er nicht abdeckt:
//! 1. **instanzweite** Zustellung (jeder sieht den Online-/Busy-Status aller),
//! 2. **gezielte** Zustellung an alle Connections eines bestimmten Nutzers
//!    (DM-Klingeln via [`ServerMessage::IncomingCall`]).
//!
//! Beides leistet dieser Dienst, indem er die Outgoing-Sender **aller**
//! Connections hält und selbst fan-out betreibt — der Broker bleibt dadurch
//! unangetastet für den channel-basierten Nachrichten-Fan-out.
//!
//! Datenschutz: ein Busy-Status (`in_call`) verrät **nie**, in welchem Channel
//! der Nutzer ist — nur, *dass* er beschäftigt ist.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;
use modo_protocol::{ChannelId, PresenceStatus, ServerMessage, UserId};
use modo_storage_sqlite::now_millis;
use tokio::sync::mpsc::UnboundedSender;

/// Ausgehender Nachrichtenkanal einer WS-Connection (Klon des Writer-`tx`).
pub type Outgoing = UnboundedSender<ServerMessage>;

#[derive(Default)]
struct UserPresence {
    /// Aktive Connections dieses Nutzers (`conn_id -> Sender`). Mehrere Geräte
    /// möglich; nur die Flanke 0↔1 löst Online/Offline-Broadcasts aus.
    conns: HashMap<u64, Outgoing>,
    /// Channels, in denen der Nutzer aktuell im Call ist. `!is_empty()` = busy.
    calls: HashSet<ChannelId>,
}

/// Instanzweiter Presence- und per-User-Zustelldienst.
#[derive(Default)]
pub struct PresenceService {
    users: DashMap<UserId, UserPresence>,
    next_conn: AtomicU64,
}

impl PresenceService {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Vergibt eine eindeutige Connection-ID (eine pro WS-Verbindung).
    pub fn next_conn_id(&self) -> u64 {
        self.next_conn.fetch_add(1, Ordering::Relaxed)
    }

    /// Registriert eine neue Connection. Schickt der **neuen** Connection einen
    /// Presence-Snapshot aller anderen Online-Nutzer und broadcastet `Online` an
    /// alle, falls dies die **erste** Connection des Nutzers war.
    pub fn connect(&self, user_id: UserId, conn_id: u64, tx: Outgoing) {
        let first = {
            let mut entry = self.users.entry(user_id).or_default();
            let was_empty = entry.conns.is_empty();
            entry.conns.insert(conn_id, tx.clone());
            was_empty
        };

        // Snapshot der anderen Online-Nutzer an die neue Connection.
        let now = now_millis();
        for item in self.users.iter() {
            let uid = *item.key();
            if uid == user_id {
                continue;
            }
            let up = item.value();
            if up.conns.is_empty() {
                continue;
            }
            let _ = tx.send(ServerMessage::PresenceChanged {
                user_id: uid,
                status: PresenceStatus::Online,
                last_active: now,
                in_call: !up.calls.is_empty(),
            });
        }

        if first {
            self.broadcast(ServerMessage::PresenceChanged {
                user_id,
                status: PresenceStatus::Online,
                last_active: now,
                in_call: false,
            });
        }
    }

    /// Entfernt eine Connection. Broadcastet `Offline`, wenn es die **letzte**
    /// Connection des Nutzers war. (Call-Cleanup erfolgt zuvor über die
    /// Call-Registry; der Eintrag wird hier final entfernt.)
    pub fn disconnect(&self, user_id: UserId, conn_id: u64) {
        let now_offline = {
            if let Some(mut entry) = self.users.get_mut(&user_id) {
                entry.conns.remove(&conn_id);
                entry.conns.is_empty()
            } else {
                false
            }
        };
        if now_offline {
            self.users.remove(&user_id);
            self.broadcast(ServerMessage::PresenceChanged {
                user_id,
                status: PresenceStatus::Offline,
                last_active: now_millis(),
                in_call: false,
            });
        }
    }

    /// Markiert den Nutzer als in `channel_id` im Call. Broadcastet `in_call:true`,
    /// wenn er vorher in **keinem** Call war (Flanke 0→1).
    pub fn mark_in_call(&self, user_id: UserId, channel_id: ChannelId) {
        let became_busy = {
            let mut entry = self.users.entry(user_id).or_default();
            let was_free = entry.calls.is_empty();
            entry.calls.insert(channel_id);
            was_free
        };
        if became_busy {
            self.broadcast(ServerMessage::PresenceChanged {
                user_id,
                status: PresenceStatus::Online,
                last_active: now_millis(),
                in_call: true,
            });
        }
    }

    /// Hebt die Call-Markierung für `channel_id` auf. Broadcastet `in_call:false`,
    /// wenn der Nutzer danach in **keinem** Call mehr ist (Flanke 1→0) und noch
    /// online ist.
    pub fn clear_in_call(&self, user_id: UserId, channel_id: ChannelId) {
        let (became_free, still_online) = {
            if let Some(mut entry) = self.users.get_mut(&user_id) {
                let was_busy = !entry.calls.is_empty();
                entry.calls.remove(&channel_id);
                (was_busy && entry.calls.is_empty(), !entry.conns.is_empty())
            } else {
                (false, false)
            }
        };
        if became_free && still_online {
            self.broadcast(ServerMessage::PresenceChanged {
                user_id,
                status: PresenceStatus::Online,
                last_active: now_millis(),
                in_call: false,
            });
        }
    }

    /// Ob der Nutzer gerade in irgendeinem Call ist.
    pub fn is_busy(&self, user_id: UserId) -> bool {
        self.users
            .get(&user_id)
            .map(|u| !u.calls.is_empty())
            .unwrap_or(false)
    }

    /// Schickt `msg` an **alle** Connections eines bestimmten Nutzers.
    pub fn send_to_user(&self, user_id: UserId, msg: ServerMessage) {
        if let Some(entry) = self.users.get(&user_id) {
            for tx in entry.conns.values() {
                let _ = tx.send(msg.clone());
            }
        }
    }

    /// Schickt `msg` an **alle** verbundenen Connections (instanzweit).
    pub fn broadcast(&self, msg: ServerMessage) {
        for entry in self.users.iter() {
            for tx in entry.value().conns.values() {
                let _ = tx.send(msg.clone());
            }
        }
    }
}
