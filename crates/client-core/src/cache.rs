//! Lokaler SQLite-Cache (läuft im dedizierten `modo-cache`-Thread).
//!
//! Der Cache ist die lokale Wahrheit über alles, was der Client vom Server
//! gesehen hat. Channel-Wechsel rendern **sofort** aus dem Cache; Server-
//! Antworten aktualisieren nur die DB und lösen — bei echter Änderung — eine
//! erneute Emission an die UI aus.
//!
//! Architektur: ein eigener OS-Thread besitzt die [`rusqlite::Connection`]
//! **exklusiv** (löst `!Sync` trivial). Er wird über [`CacheRequest`] gefüttert
//! und schiebt Ergebnisse über denselben `event_tx` wie der Netzwerk-Thread an
//! die UI. Bewusst getrennt vom Netzwerk-Thread: dort liefe ein synchroner
//! Bulk-Insert (~5–30 ms) auf derselben `current_thread`-Runtime wie die
//! WebSocket-Tasks und würde diese blockieren.

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;

use crossbeam_channel::{Receiver, Sender};
use rusqlite::{params, Connection, OptionalExtension};

use modo_client_platform::paths::cache_dir;
use modo_protocol::{ChannelDto, ChannelId, ChannelKind, MessageDto, MessageId, UserDto};

use crate::CoreEvent;

/// Wie viele der jüngsten Nachrichten eines Channels in die UI geladen werden
/// (Arbeitsfenster). Klein genug, dass das initiale Shaping nie ruckelt; ältere
/// werden beim Hochscrollen nachgeladen ([`CacheRequest`]-Konsumenten via Netzwerk).
const INITIAL_LIMIT: i64 = 80;

/// Anfragen an den Cache-Thread.
pub(crate) enum CacheRequest {
    /// DB für einen Server öffnen/migrieren (nach erfolgreichem Connect).
    Open { base_url: String },
    /// Startup-Hydration: Channel-Liste + zuletzt offener Channel der offenen DB
    /// an die UI emittieren, damit die Sidebar (und der letzte Channel) **vor** der
    /// Netzwerk-Antwort stehen.
    Hydrate,
    /// Den zuletzt geöffneten Channel merken (für die Wiederherstellung beim Start).
    SetLastChannel(ChannelId),
    /// Jüngste Nachrichten eines Channels aus dem Cache laden und **sofort** an
    /// die UI emittieren (`from_cache = true`).
    LoadChannel { channel_id: ChannelId },
    /// Channel-Liste persistieren (ersetzt die gesamte Mitgliedschaftsliste).
    UpsertChannels(Vec<ChannelDto>),
    /// Nachrichten persistieren. Bei `emit` wird nach dem Merge das aktuelle
    /// Fenster erneut an die UI emittiert (`from_cache = false`).
    UpsertMessages {
        channel_id: ChannelId,
        messages: Vec<MessageDto>,
        emit: bool,
    },
    /// Eine via WebSocket eingetroffene Nachricht persistieren und als
    /// [`CoreEvent::MessageCreated`] an die UI weiterreichen.
    LiveMessage(MessageDto),
    /// Eine bearbeitete Nachricht im Cache aktualisieren und
    /// [`CoreEvent::MessageUpdated`] emittieren.
    EditMessage {
        message_id: MessageId,
        channel_id: ChannelId,
        body: String,
        edited_at: i64,
    },
    /// Eine gelöschte Nachricht (Soft-Delete) markieren und
    /// [`CoreEvent::MessageDeleted`] emittieren.
    DeleteMessage {
        message_id: MessageId,
        channel_id: ChannelId,
    },
    /// Workspace-Nutzer persistieren.
    UpsertUsers(Vec<UserDto>),
    /// Thread beenden.
    Shutdown,
}

/// Schema-Migrationen, indexgleich zu `PRAGMA user_version` (1-basiert).
///
/// Hybrid-Ansatz: indizierte Schlüsselspalten für Sortierung/Range-Queries plus
/// ein JSON-Blob des vollständigen DTO (toleriert neue DTO-Felder ohne Migration).
const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE IF NOT EXISTS channels (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    json        TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    id          TEXT PRIMARY KEY,
    channel_id  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    deleted     INTEGER NOT NULL DEFAULT 0,
    json        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_channel_id_id ON messages(channel_id, id);
CREATE TABLE IF NOT EXISTS users (
    id   TEXT PRIMARY KEY,
    json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#];

/// Haupt-Loop des Cache-Threads. Hält die `Connection` exklusiv; eine fehlende
/// DB (Öffnen fehlgeschlagen) deaktiviert den Cache, ohne die App zu blockieren.
pub(crate) fn run(rx: Receiver<CacheRequest>, event_tx: Sender<CoreEvent>) {
    let mut db: Option<Connection> = None;
    let mut open_for: Option<String> = None;
    // Signatur des zuletzt an die UI emittierten Fensters je Channel — um beim
    // Server-Reconcile ein unnötiges Re-Layout zu vermeiden, wenn nichts neu ist.
    let mut sigs: HashMap<ChannelId, u64> = HashMap::new();

    while let Ok(req) = rx.recv() {
        match req {
            CacheRequest::Open { base_url } => {
                if open_for.as_deref() == Some(base_url.as_str()) && db.is_some() {
                    continue; // bereits offen
                }
                db = open_db(&base_url);
                open_for = db.is_some().then(|| base_url.clone());
            }
            CacheRequest::Hydrate => {
                if let Some(conn) = db.as_ref() {
                    match load_channels(conn) {
                        // Nur emittieren, wenn der Cache etwas weiß — sonst kein
                        // unnötiges Leeren der (ohnehin leeren) Sidebar.
                        Ok(channels) if !channels.is_empty() => {
                            let last_channel = read_last_channel(conn);
                            let _ = event_tx.send(CoreEvent::Hydrated {
                                channels,
                                last_channel,
                            });
                        }
                        Ok(_) => {}
                        Err(e) => tracing::warn!(%e, "Cache: Hydration der Channels fehlgeschlagen"),
                    }
                }
            }
            CacheRequest::SetLastChannel(channel_id) => {
                if let Some(conn) = db.as_ref() {
                    if let Err(e) = conn.execute(
                        "INSERT INTO meta(key, value) VALUES('last_channel', ?1)
                         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                        params![channel_id.to_string()],
                    ) {
                        tracing::warn!(%e, "Cache: letzter Channel konnte nicht gemerkt werden");
                    }
                }
            }
            CacheRequest::LoadChannel { channel_id } => {
                if let Some(conn) = db.as_ref() {
                    if let Ok(messages) = load_recent(conn, channel_id, INITIAL_LIMIT) {
                        sigs.insert(channel_id, window_signature(&messages));
                        let _ = event_tx.send(CoreEvent::ChannelMessages {
                            channel_id,
                            messages,
                            from_cache: true,
                        });
                    }
                }
                // Kein Cache → keine Sofort-Antwort; das Netzwerk liefert gleich nach.
            }
            CacheRequest::UpsertChannels(channels) => {
                if let Some(conn) = db.as_mut() {
                    if let Err(e) = replace_channels(conn, &channels) {
                        tracing::warn!(%e, "Cache: Channels konnten nicht gespeichert werden");
                    }
                }
            }
            CacheRequest::UpsertMessages {
                channel_id,
                messages,
                emit,
            } => match db.as_mut() {
                Some(conn) => {
                    if let Err(e) = upsert_messages(conn, &messages) {
                        tracing::warn!(%e, "Cache: Nachrichten konnten nicht gespeichert werden");
                    }
                    if emit {
                        if let Ok(window) = load_recent(conn, channel_id, INITIAL_LIMIT) {
                            // Nur emittieren, wenn sich das Fenster ggü. der zuletzt
                            // gezeigten Fassung tatsächlich geändert hat.
                            let sig = window_signature(&window);
                            if sigs.get(&channel_id) != Some(&sig) {
                                sigs.insert(channel_id, sig);
                                let _ = event_tx.send(CoreEvent::ChannelMessages {
                                    channel_id,
                                    messages: window,
                                    from_cache: false,
                                });
                            }
                        }
                    }
                }
                None if emit => {
                    // Cache deaktiviert → Server-Nachrichten direkt durchreichen,
                    // damit die UI trotzdem etwas anzeigt (Degradation auf Netzwerk).
                    let _ = event_tx.send(CoreEvent::ChannelMessages {
                        channel_id,
                        messages,
                        from_cache: false,
                    });
                }
                None => {}
            },
            CacheRequest::LiveMessage(message) => {
                // Erst persistieren (DB bleibt autoritativ), dann an die UI. Bei
                // deaktiviertem Cache trotzdem emittieren, damit nichts verloren geht.
                if let Some(conn) = db.as_mut() {
                    if let Err(e) = upsert_messages(conn, std::slice::from_ref(&message)) {
                        tracing::warn!(%e, "Cache: Live-Nachricht konnte nicht gespeichert werden");
                    }
                }
                let _ = event_tx.send(CoreEvent::MessageCreated(message));
            }
            CacheRequest::EditMessage {
                message_id,
                channel_id,
                body,
                edited_at,
            } => {
                if let Some(conn) = db.as_mut() {
                    if let Err(e) = edit_message(conn, message_id, &body, edited_at) {
                        tracing::warn!(%e, "Cache: Edit konnte nicht gespeichert werden");
                    }
                }
                let _ = event_tx.send(CoreEvent::MessageUpdated {
                    message_id,
                    channel_id,
                    body,
                    edited_at,
                });
            }
            CacheRequest::DeleteMessage {
                message_id,
                channel_id,
            } => {
                if let Some(conn) = db.as_mut() {
                    if let Err(e) = conn.execute(
                        "UPDATE messages SET deleted = 1 WHERE id = ?1",
                        params![message_id.to_string()],
                    ) {
                        tracing::warn!(%e, "Cache: Delete konnte nicht gespeichert werden");
                    }
                }
                let _ = event_tx.send(CoreEvent::MessageDeleted {
                    message_id,
                    channel_id,
                });
            }
            CacheRequest::UpsertUsers(users) => {
                if let Some(conn) = db.as_mut() {
                    if let Err(e) = upsert_users(conn, &users) {
                        tracing::warn!(%e, "Cache: Nutzer konnten nicht gespeichert werden");
                    }
                }
            }
            CacheRequest::Shutdown => break,
        }
    }
}

/// Wandelt eine (normalisierte) Server-URL in einen dateisystemtauglichen,
/// deterministischen Dateinamen um — gut lesbar fürs Debugging.
fn db_filename(base_url: &str) -> String {
    let mut sane: String = base_url
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    sane.truncate(120);
    format!("{sane}.sqlite3")
}

/// Öffnet (und migriert) die Cache-DB für einen Server. Bei Korruption oder
/// Migrationsfehler wird die Datei verworfen und neu angelegt — der Cache ist
/// jederzeit aus dem Netzwerk wiederherstellbar.
fn open_db(base_url: &str) -> Option<Connection> {
    let dir = cache_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(%e, "Cache-Verzeichnis konnte nicht angelegt werden — Cache deaktiviert");
        return None;
    }
    let path = dir.join(db_filename(base_url));

    match try_open(&path) {
        Ok(conn) => Some(conn),
        Err(e) => {
            tracing::warn!(%e, ?path, "Cache-DB fehlerhaft — wird verworfen und neu angelegt");
            remove_db_files(&path);
            try_open(&path)
                .map_err(|e| tracing::warn!(%e, "Cache-DB nicht öffenbar — Cache deaktiviert"))
                .ok()
        }
    }
}

fn try_open(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA busy_timeout=5000;
         PRAGMA foreign_keys=ON;
         PRAGMA cache_size=-16000;",
    )?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Entfernt DB-Datei samt WAL/SHM-Seitenkanal (bei Korruptions-Recovery).
fn remove_db_files(path: &Path) {
    let p = path.to_string_lossy();
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{p}-wal"));
    let _ = std::fs::remove_file(format!("{p}-shm"));
}

/// Wendet ausstehende Migrationen an. `user_version` ist die Quelle der Wahrheit;
/// jede Migration läuft transaktional.
fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        // Integer aus `enumerate` — kein Injection-Risiko, daher inline (PRAGMA
        // erlaubt keine gebundenen Parameter und ist transaktionssicher).
        tx.execute_batch(&format!("PRAGMA user_version = {};", (i as i64) + 1))?;
        tx.commit()?;
    }
    Ok(())
}

/// Ersetzt die gesamte Channel-Mitgliedschaft (`LoadChannels` liefert die volle
/// Liste; verlassene Channels verschwinden so auch aus der Hydration-Sidebar).
/// Nachrichten bleiben unberührt.
fn replace_channels(conn: &mut Connection, channels: &[ChannelDto]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM channels", [])?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO channels(id, name, kind, created_at, json) VALUES(?1, ?2, ?3, ?4, ?5)",
        )?;
        for c in channels {
            let kind = match c.kind {
                ChannelKind::Channel => "channel",
                ChannelKind::Dm => "dm",
            };
            let json = serde_json::to_string(c).unwrap_or_default();
            stmt.execute(params![c.id.to_string(), c.name, kind, c.created_at, json])?;
        }
    }
    tx.commit()
}

/// Liest den zuletzt geöffneten Channel aus `meta` (falls gemerkt und parsebar).
fn read_last_channel(conn: &Connection) -> Option<ChannelId> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'last_channel'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    value.and_then(|s| ChannelId::from_str(&s).ok())
}

/// Lädt alle gecachten Channels (chronologisch nach Erstellung). Die UI gruppiert
/// selbst nach `kind`; das Netzwerk reconciliiert anschließend die kanonische Liste.
fn load_channels(conn: &Connection) -> rusqlite::Result<Vec<ChannelDto>> {
    let mut stmt =
        conn.prepare_cached("SELECT json FROM channels ORDER BY created_at ASC, id ASC")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        match serde_json::from_str::<ChannelDto>(&row?) {
            Ok(c) => out.push(c),
            Err(e) => tracing::warn!(%e, "Cache: ungültiges Channel-JSON übersprungen"),
        }
    }
    Ok(out)
}

/// Upsert per Message-ID. `deleted` wird beim Konflikt **nicht** zurückgesetzt,
/// damit ein lokaler Soft-Delete sticky bleibt; neue Zeilen sind nicht gelöscht.
fn upsert_messages(conn: &mut Connection, messages: &[MessageDto]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO messages(id, channel_id, created_at, deleted, json)
             VALUES(?1, ?2, ?3, 0, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 channel_id = excluded.channel_id,
                 created_at = excluded.created_at,
                 json       = excluded.json",
        )?;
        for m in messages {
            let json = serde_json::to_string(m).unwrap_or_default();
            stmt.execute(params![
                m.id.to_string(),
                m.channel_id.to_string(),
                m.created_at,
                json
            ])?;
        }
    }
    tx.commit()
}

/// Aktualisiert Body + `edited_at` im JSON-Blob einer Nachricht (read-modify-write).
/// Fehlt die Nachricht lokal, ist das ein No-Op (die UI hält ggf. eine eigene Kopie).
fn edit_message(
    conn: &Connection,
    message_id: MessageId,
    body: &str,
    edited_at: i64,
) -> rusqlite::Result<()> {
    let id = message_id.to_string();
    let json: Option<String> = conn
        .query_row("SELECT json FROM messages WHERE id = ?1", [&id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(json) = json else { return Ok(()) };
    let Ok(mut m) = serde_json::from_str::<MessageDto>(&json) else {
        return Ok(());
    };
    m.body = body.to_string();
    m.edited_at = Some(edited_at);
    let new = serde_json::to_string(&m).unwrap_or(json);
    conn.execute(
        "UPDATE messages SET json = ?2 WHERE id = ?1",
        params![id, new],
    )?;
    Ok(())
}

/// Billige Signatur des sichtbaren Fensters: erfasst alle render-relevanten Felder,
/// um beim Reconcile ein identisches Fenster zu erkennen (kein Re-Layout).
fn window_signature(messages: &[MessageDto]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    messages.len().hash(&mut h);
    for m in messages {
        m.id.hash(&mut h);
        m.body.hash(&mut h);
        m.edited_at.hash(&mut h);
        m.reply_count.hash(&mut h);
        m.reactions.len().hash(&mut h);
        for r in &m.reactions {
            r.emoji.hash(&mut h);
            r.count.hash(&mut h);
            r.me.hash(&mut h);
        }
    }
    h.finish()
}

fn upsert_users(conn: &mut Connection, users: &[UserDto]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO users(id, json) VALUES(?1, ?2)
             ON CONFLICT(id) DO UPDATE SET json = excluded.json",
        )?;
        for u in users {
            let json = serde_json::to_string(u).unwrap_or_default();
            stmt.execute(params![u.id.to_string(), json])?;
        }
    }
    tx.commit()
}

/// Lädt die jüngsten `limit` nicht gelöschten Nachrichten eines Channels in
/// chronologisch **aufsteigender** Reihenfolge (älteste zuerst — so erwartet es
/// die UI, neueste unten). IDs sind UUID v7 → `ORDER BY id` == chronologisch.
fn load_recent(
    conn: &Connection,
    channel_id: ChannelId,
    limit: i64,
) -> rusqlite::Result<Vec<MessageDto>> {
    let mut stmt = conn.prepare_cached(
        "SELECT json FROM messages
         WHERE channel_id = ?1 AND deleted = 0
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![channel_id.to_string(), limit], |row| {
        row.get::<_, String>(0)
    })?;
    let mut out = Vec::new();
    for row in rows {
        match serde_json::from_str::<MessageDto>(&row?) {
            Ok(m) => out.push(m),
            Err(e) => tracing::warn!(%e, "Cache: ungültiges Message-JSON übersprungen"),
        }
    }
    out.reverse();
    Ok(out)
}
