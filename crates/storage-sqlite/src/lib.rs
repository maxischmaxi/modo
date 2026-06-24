//! # modo-storage-sqlite
//!
//! SQLite-Implementierung der [`modo_domain`]-Repository-Traits.
//!
//! Concurrency-Modell (kritisch für SQLite): WAL-Journal plus **ein
//! Writer-Pool** (`max_connections = 1`, serialisiert alle Schreibvorgänge) und
//! ein **Reader-Pool** für parallele Lesezugriffe. Das entspricht dem
//! Single-Writer-Modell von SQLite und vermeidet `busy_timeout`-Lock-Starvation.
//!
//! Es werden bewusst **Runtime-Queries** (kein `query!`-Makro) verwendet, damit
//! der Build keine erreichbare DB bzw. `.sqlx`-Offline-Cache benötigt — wichtig
//! für den schlanken Docker-Build.

use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use modo_domain::{
    Channel, ChannelMember, ChannelRepo, DomainError, Message, MessageRepo, Millis, NewChannel,
    NewMessage, NewServerSettings, NewSession, NewUser, ServerSettings, Session, SessionRepo,
    SettingsRepo, Store, User, UserRepo,
};
use modo_protocol::{ChannelId, MessageId, SessionId, UserId};
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::Row;

const READER_CONNECTIONS: u32 = 4;

/// Aktueller Zeitstempel in Unix-Millisekunden (UTC).
#[must_use]
pub fn now_millis() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as Millis
}

/// SQLite-gestützte Speicherimplementierung.
pub struct SqliteStore {
    writer: SqlitePool,
    reader: SqlitePool,
}

impl SqliteStore {
    /// Öffnet (und erstellt bei Bedarf) die Datenbank, setzt die PRAGMAs und
    /// wendet ausstehende Migrationen an.
    ///
    /// # Errors
    /// Bei Verbindungs- oder Migrationsfehlern.
    pub async fn connect(path: &str) -> anyhow::Result<Self> {
        let base = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true)
            .pragma("cache_size", "-16000");

        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(base.clone())
            .await?;

        let reader = SqlitePoolOptions::new()
            .max_connections(READER_CONNECTIONS)
            .connect_with(base)
            .await?;

        sqlx::migrate!().run(&writer).await?;
        tracing::info!(
            path,
            "SQLite verbunden (WAL, 1 Writer / {READER_CONNECTIONS} Reader)"
        );

        Ok(Self { writer, reader })
    }
}

fn backend(e: impl std::fmt::Display) -> DomainError {
    DomainError::Backend(e.to_string())
}

fn parse_user_id(s: &str) -> Result<UserId, DomainError> {
    UserId::from_str(s).map_err(backend)
}

fn parse_session_id(s: &str) -> Result<SessionId, DomainError> {
    SessionId::from_str(s).map_err(backend)
}

/// Baut ein [`User`] aus einer Ergebniszeile.
fn user_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<User, DomainError> {
    Ok(User {
        id: parse_user_id(row.try_get("id").map_err(backend)?)?,
        email: row.try_get("email").map_err(backend)?,
        username: row.try_get("username").map_err(backend)?,
        display_name: row.try_get("display_name").map_err(backend)?,
        password_hash: row.try_get("password_hash").map_err(backend)?,
        role: row.try_get("role").map_err(backend)?,
        created_at: row.try_get("created_at").map_err(backend)?,
        updated_at: row.try_get("updated_at").map_err(backend)?,
    })
}

fn session_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Session, DomainError> {
    Ok(Session {
        id: parse_session_id(row.try_get("id").map_err(backend)?)?,
        user_id: parse_user_id(row.try_get("user_id").map_err(backend)?)?,
        access_token_hash: row.try_get("access_token_hash").map_err(backend)?,
        refresh_token_hash: row.try_get("refresh_token_hash").map_err(backend)?,
        created_at: row.try_get("created_at").map_err(backend)?,
        last_used_at: row.try_get("last_used_at").map_err(backend)?,
        access_expires_at: row.try_get("access_expires_at").map_err(backend)?,
        refresh_expires_at: row.try_get("refresh_expires_at").map_err(backend)?,
        revoked_at: row.try_get("revoked_at").map_err(backend)?,
    })
}

fn parse_channel_id(s: &str) -> Result<ChannelId, DomainError> {
    ChannelId::from_str(s).map_err(backend)
}

fn parse_message_id(s: &str) -> Result<MessageId, DomainError> {
    MessageId::from_str(s).map_err(backend)
}

fn opt_parse_message_id(s: Option<String>) -> Result<Option<MessageId>, DomainError> {
    s.map(|v| parse_message_id(&v)).transpose()
}

fn channel_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Channel, DomainError> {
    let created_by: Option<String> = row.try_get("created_by").map_err(backend)?;
    let is_private: i64 = row.try_get("is_private").map_err(backend)?;
    Ok(Channel {
        id: parse_channel_id(row.try_get("id").map_err(backend)?)?,
        name: row.try_get("name").map_err(backend)?,
        topic: row.try_get("topic").map_err(backend)?,
        is_private: is_private != 0,
        kind: row.try_get("kind").map_err(backend)?,
        created_by: created_by.map(|s| parse_user_id(&s)).transpose()?,
        created_at: row.try_get("created_at").map_err(backend)?,
        last_seq: row.try_get("last_seq").map_err(backend)?,
    })
}

fn message_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Message, DomainError> {
    let thread_parent_id: Option<String> = row.try_get("thread_parent_id").map_err(backend)?;
    Ok(Message {
        id: parse_message_id(row.try_get("id").map_err(backend)?)?,
        channel_id: parse_channel_id(row.try_get("channel_id").map_err(backend)?)?,
        author_id: parse_user_id(row.try_get("author_id").map_err(backend)?)?,
        seq: row.try_get("seq").map_err(backend)?,
        body: row.try_get("body").map_err(backend)?,
        thread_parent_id: opt_parse_message_id(thread_parent_id)?,
        created_at: row.try_get("created_at").map_err(backend)?,
        edited_at: row.try_get("edited_at").map_err(backend)?,
        reply_count: row.try_get("reply_count").map_err(backend)?,
    })
}

const USER_COLS: &str =
    "id, email, username, display_name, password_hash, role, created_at, updated_at";
/// Wie [`USER_COLS`], aber `u.`-qualifiziert für Joins, in denen eine andere
/// Tabelle ein gleichnamiges `role` mitbringt (z. B. `channel_members`).
const USER_COLS_U: &str =
    "u.id, u.email, u.username, u.display_name, u.password_hash, u.role, u.created_at, u.updated_at";
const SESSION_COLS: &str = "id, user_id, access_token_hash, refresh_token_hash, created_at, \
     last_used_at, access_expires_at, refresh_expires_at, revoked_at";
const CHANNEL_COLS: &str = "id, name, topic, is_private, kind, created_by, created_at, last_seq";
const MESSAGE_COLS: &str = "id, channel_id, author_id, seq, body, thread_parent_id, created_at, \
     edited_at, reply_count";

#[async_trait]
impl UserRepo for SqliteStore {
    async fn create_user(&self, new: NewUser) -> Result<User, DomainError> {
        let id = UserId::generate();
        let now = now_millis();

        let result = sqlx::query(
            "INSERT INTO users (id, email, username, display_name, password_hash, role, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'member', ?6, ?6)",
        )
        .bind(id.to_string())
        .bind(&new.email)
        .bind(&new.username)
        .bind(&new.display_name)
        .bind(&new.password_hash)
        .bind(now)
        .execute(&self.writer)
        .await;

        if let Err(sqlx::Error::Database(db)) = &result {
            if db.is_unique_violation() {
                return Err(DomainError::Conflict(
                    "Email oder Benutzername bereits vergeben".into(),
                ));
            }
        }
        result.map_err(backend)?;

        Ok(User {
            id,
            email: new.email,
            username: new.username,
            display_name: new.display_name,
            password_hash: new.password_hash,
            role: "member".to_string(),
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let row = sqlx::query(&format!("SELECT {USER_COLS} FROM users WHERE id = ?1"))
            .bind(id.to_string())
            .fetch_optional(&self.reader)
            .await
            .map_err(backend)?;
        row.as_ref().map(user_from_row).transpose()
    }

    async fn find_by_login(&self, login: &str) -> Result<Option<User>, DomainError> {
        let row = sqlx::query(&format!(
            "SELECT {USER_COLS} FROM users \
             WHERE email = ?1 COLLATE NOCASE OR username = ?1 COLLATE NOCASE LIMIT 1"
        ))
        .bind(login)
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;
        row.as_ref().map(user_from_row).transpose()
    }

    async fn list_users(&self) -> Result<Vec<User>, DomainError> {
        let rows = sqlx::query(&format!(
            "SELECT {USER_COLS} FROM users ORDER BY username COLLATE NOCASE"
        ))
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;
        rows.iter().map(user_from_row).collect()
    }
}

#[async_trait]
impl SessionRepo for SqliteStore {
    async fn create_session(&self, new: NewSession) -> Result<Session, DomainError> {
        let id = SessionId::generate();
        let now = now_millis();

        sqlx::query(
            "INSERT INTO sessions (id, user_id, access_token_hash, refresh_token_hash, \
             created_at, last_used_at, access_expires_at, refresh_expires_at, revoked_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, NULL)",
        )
        .bind(id.to_string())
        .bind(new.user_id.to_string())
        .bind(&new.access_token_hash)
        .bind(&new.refresh_token_hash)
        .bind(now)
        .bind(new.access_expires_at)
        .bind(new.refresh_expires_at)
        .execute(&self.writer)
        .await
        .map_err(backend)?;

        Ok(Session {
            id,
            user_id: new.user_id,
            access_token_hash: new.access_token_hash,
            refresh_token_hash: new.refresh_token_hash,
            created_at: now,
            last_used_at: now,
            access_expires_at: new.access_expires_at,
            refresh_expires_at: new.refresh_expires_at,
            revoked_at: None,
        })
    }

    async fn find_by_access_hash(&self, hash: &str) -> Result<Option<Session>, DomainError> {
        let row = sqlx::query(&format!(
            "SELECT {SESSION_COLS} FROM sessions WHERE access_token_hash = ?1"
        ))
        .bind(hash)
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;
        row.as_ref().map(session_from_row).transpose()
    }

    async fn find_by_refresh_hash(&self, hash: &str) -> Result<Option<Session>, DomainError> {
        let row = sqlx::query(&format!(
            "SELECT {SESSION_COLS} FROM sessions WHERE refresh_token_hash = ?1"
        ))
        .bind(hash)
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;
        row.as_ref().map(session_from_row).transpose()
    }

    async fn rotate(
        &self,
        id: SessionId,
        access_token_hash: &str,
        refresh_token_hash: &str,
        access_expires_at: Millis,
        refresh_expires_at: Millis,
        now: Millis,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "UPDATE sessions SET access_token_hash = ?2, refresh_token_hash = ?3, \
             access_expires_at = ?4, refresh_expires_at = ?5, last_used_at = ?6 WHERE id = ?1",
        )
        .bind(id.to_string())
        .bind(access_token_hash)
        .bind(refresh_token_hash)
        .bind(access_expires_at)
        .bind(refresh_expires_at)
        .bind(now)
        .execute(&self.writer)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn revoke(&self, id: SessionId, now: Millis) -> Result<(), DomainError> {
        sqlx::query("UPDATE sessions SET revoked_at = ?2 WHERE id = ?1")
            .bind(id.to_string())
            .bind(now)
            .execute(&self.writer)
            .await
            .map_err(backend)?;
        Ok(())
    }

    async fn touch(&self, id: SessionId, now: Millis) -> Result<(), DomainError> {
        sqlx::query("UPDATE sessions SET last_used_at = ?2 WHERE id = ?1")
            .bind(id.to_string())
            .bind(now)
            .execute(&self.writer)
            .await
            .map_err(backend)?;
        Ok(())
    }
}

#[async_trait]
impl ChannelRepo for SqliteStore {
    async fn create_channel(&self, new: NewChannel) -> Result<Channel, DomainError> {
        let id = ChannelId::generate();
        let now = now_millis();

        let result = sqlx::query(
            "INSERT INTO channels (id, name, topic, is_private, kind, created_by, created_at, last_seq) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
        )
        .bind(id.to_string())
        .bind(&new.name)
        .bind(&new.topic)
        .bind(i64::from(new.is_private))
        .bind(&new.kind)
        .bind(new.created_by.to_string())
        .bind(now)
        .execute(&self.writer)
        .await;

        if let Err(sqlx::Error::Database(db)) = &result {
            if db.is_unique_violation() {
                return Err(DomainError::Conflict(
                    "Channel-Name bereits vergeben".into(),
                ));
            }
        }
        result.map_err(backend)?;

        Ok(Channel {
            id,
            name: new.name,
            topic: new.topic,
            is_private: new.is_private,
            kind: new.kind,
            created_by: Some(new.created_by),
            created_at: now,
            last_seq: 0,
        })
    }

    async fn get_channel(&self, id: ChannelId) -> Result<Option<Channel>, DomainError> {
        let row = sqlx::query(&format!(
            "SELECT {CHANNEL_COLS} FROM channels WHERE id = ?1"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;
        row.as_ref().map(channel_from_row).transpose()
    }

    async fn list_public_channels(&self) -> Result<Vec<Channel>, DomainError> {
        let rows = sqlx::query(&format!(
            "SELECT {CHANNEL_COLS} FROM channels \
             WHERE kind = 'channel' AND is_private = 0 AND archived_at IS NULL \
             ORDER BY name COLLATE NOCASE"
        ))
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;
        rows.iter().map(channel_from_row).collect()
    }

    async fn list_channels_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<Channel>, DomainError> {
        // `c.`-Qualifizierung, weil `channel_members` u. a. `joined_at` mitbringt;
        // die selektierten Channel-Spalten kollidieren aber nicht.
        let rows = sqlx::query(&format!(
            "SELECT {CHANNEL_COLS} FROM channels c \
             JOIN channel_members m ON m.channel_id = c.id \
             WHERE m.user_id = ?1 AND c.kind = 'channel' AND c.archived_at IS NULL \
             ORDER BY c.name COLLATE NOCASE"
        ))
        .bind(user_id.to_string())
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;
        rows.iter().map(channel_from_row).collect()
    }

    async fn add_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
        role: &str,
        now: Millis,
    ) -> Result<(), DomainError> {
        sqlx::query(
            "INSERT OR IGNORE INTO channel_members (channel_id, user_id, role, joined_at) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(channel_id.to_string())
        .bind(user_id.to_string())
        .bind(role)
        .bind(now)
        .execute(&self.writer)
        .await
        .map_err(backend)?;
        Ok(())
    }

    async fn remove_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Result<(), DomainError> {
        sqlx::query("DELETE FROM channel_members WHERE channel_id = ?1 AND user_id = ?2")
            .bind(channel_id.to_string())
            .bind(user_id.to_string())
            .execute(&self.writer)
            .await
            .map_err(backend)?;
        Ok(())
    }

    async fn list_members(
        &self,
        channel_id: ChannelId,
    ) -> Result<Vec<ChannelMember>, DomainError> {
        // `m.role`/`m.joined_at` werden umbenannt, damit `user_from_row` die
        // Workspace-Felder (inkl. `u.role`) unverändert lesen kann.
        let rows = sqlx::query(&format!(
            "SELECT {USER_COLS_U}, m.role AS channel_role, m.joined_at AS member_joined_at \
             FROM channel_members m JOIN users u ON u.id = m.user_id \
             WHERE m.channel_id = ?1 ORDER BY u.username COLLATE NOCASE"
        ))
        .bind(channel_id.to_string())
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;

        rows.iter()
            .map(|row| {
                Ok(ChannelMember {
                    user: user_from_row(row)?,
                    role: row.try_get("channel_role").map_err(backend)?,
                    joined_at: row.try_get("member_joined_at").map_err(backend)?,
                })
            })
            .collect()
    }

    async fn is_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Result<bool, DomainError> {
        let row = sqlx::query(
            "SELECT 1 FROM channel_members WHERE channel_id = ?1 AND user_id = ?2 LIMIT 1",
        )
        .bind(channel_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;
        Ok(row.is_some())
    }
}

#[async_trait]
impl MessageRepo for SqliteStore {
    async fn insert_message(&self, new: NewMessage) -> Result<Message, DomainError> {
        let id = MessageId::generate();
        let now = now_millis();

        let mut tx = self.writer.begin().await.map_err(backend)?;

        // Nächste seq des Channels atomar vergeben (Writer-Pool ist single-conn).
        let seq: i64 = sqlx::query(
            "UPDATE channels SET last_seq = last_seq + 1 WHERE id = ?1 RETURNING last_seq",
        )
        .bind(new.channel_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(backend)?
        .ok_or(DomainError::NotFound)?
        .try_get("last_seq")
        .map_err(backend)?;

        let insert = sqlx::query(
            "INSERT INTO messages (id, channel_id, author_id, seq, body, thread_parent_id, \
             client_msg_id, created_at, reply_count) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
        )
        .bind(id.to_string())
        .bind(new.channel_id.to_string())
        .bind(new.author_id.to_string())
        .bind(seq)
        .bind(&new.body)
        .bind(new.thread_parent_id.map(|m| m.to_string()))
        .bind(&new.client_msg_id)
        .bind(now)
        .execute(&mut *tx)
        .await;

        if let Err(sqlx::Error::Database(db)) = &insert {
            if db.is_unique_violation() {
                // tx wird beim Drop zurückgerollt.
                return Err(DomainError::Conflict("Nachricht bereits gesendet".into()));
            }
        }
        insert.map_err(backend)?;

        // Thread-Antwortzähler erhöhen.
        if let Some(parent) = new.thread_parent_id {
            sqlx::query("UPDATE messages SET reply_count = reply_count + 1 WHERE id = ?1")
                .bind(parent.to_string())
                .execute(&mut *tx)
                .await
                .map_err(backend)?;
        }

        tx.commit().await.map_err(backend)?;

        Ok(Message {
            id,
            channel_id: new.channel_id,
            author_id: new.author_id,
            seq,
            body: new.body,
            thread_parent_id: new.thread_parent_id,
            created_at: now,
            edited_at: None,
            reply_count: 0,
        })
    }

    async fn page_before(
        &self,
        channel_id: ChannelId,
        before: Option<MessageId>,
        limit: i64,
    ) -> Result<Vec<Message>, DomainError> {
        let rows = sqlx::query(&format!(
            "SELECT {MESSAGE_COLS} FROM messages \
             WHERE channel_id = ?1 AND deleted_at IS NULL \
               AND (?2 IS NULL OR seq < COALESCE( \
                     (SELECT seq FROM messages WHERE id = ?2), 9223372036854775807)) \
             ORDER BY seq DESC LIMIT ?3"
        ))
        .bind(channel_id.to_string())
        .bind(before.map(|m| m.to_string()))
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;

        let mut messages: Vec<Message> = rows
            .iter()
            .map(message_from_row)
            .collect::<Result<_, _>>()?;
        messages.reverse(); // aufsteigend nach seq
        Ok(messages)
    }

    async fn edit_message(
        &self,
        id: MessageId,
        author_id: UserId,
        new_body: &str,
        now: Millis,
    ) -> Result<Message, DomainError> {
        let row = sqlx::query(&format!(
            "UPDATE messages SET body = ?3, edited_at = ?4 \
             WHERE id = ?1 AND author_id = ?2 AND deleted_at IS NULL RETURNING {MESSAGE_COLS}"
        ))
        .bind(id.to_string())
        .bind(author_id.to_string())
        .bind(new_body)
        .bind(now)
        .fetch_optional(&self.writer)
        .await
        .map_err(backend)?;

        match row {
            Some(r) => message_from_row(&r),
            None => Err(DomainError::NotFound),
        }
    }

    async fn delete_message(
        &self,
        id: MessageId,
        author_id: UserId,
        now: Millis,
    ) -> Result<ChannelId, DomainError> {
        let row = sqlx::query(
            "UPDATE messages SET deleted_at = ?3 \
             WHERE id = ?1 AND author_id = ?2 AND deleted_at IS NULL RETURNING channel_id",
        )
        .bind(id.to_string())
        .bind(author_id.to_string())
        .bind(now)
        .fetch_optional(&self.writer)
        .await
        .map_err(backend)?;

        match row {
            Some(r) => parse_channel_id(r.try_get("channel_id").map_err(backend)?),
            None => Err(DomainError::NotFound),
        }
    }

    async fn get_thread(
        &self,
        parent_id: MessageId,
        limit: i64,
    ) -> Result<Vec<Message>, DomainError> {
        let rows = sqlx::query(&format!(
            "SELECT {MESSAGE_COLS} FROM messages \
             WHERE thread_parent_id = ?1 AND deleted_at IS NULL ORDER BY seq ASC LIMIT ?2"
        ))
        .bind(parent_id.to_string())
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.reader)
        .await
        .map_err(backend)?;
        rows.iter().map(message_from_row).collect()
    }
}

#[async_trait]
impl SettingsRepo for SqliteStore {
    async fn get_settings(&self) -> Result<Option<ServerSettings>, DomainError> {
        let row = sqlx::query(
            "SELECT server_name, registration_open, setup_completed_at \
             FROM server_settings WHERE id = 1",
        )
        .fetch_optional(&self.reader)
        .await
        .map_err(backend)?;

        let Some(row) = row else { return Ok(None) };
        let registration_open: i64 = row.try_get("registration_open").map_err(backend)?;
        Ok(Some(ServerSettings {
            server_name: row.try_get("server_name").map_err(backend)?,
            registration_open: registration_open != 0,
            setup_completed_at: row.try_get("setup_completed_at").map_err(backend)?,
        }))
    }

    async fn initialize_server(
        &self,
        admin: NewUser,
        settings: NewServerSettings,
    ) -> Result<User, DomainError> {
        let id = UserId::generate();
        let now = now_millis();

        let mut tx = self.writer.begin().await.map_err(backend)?;

        // Admin-Account anlegen.
        let user_res = sqlx::query(
            "INSERT INTO users (id, email, username, display_name, password_hash, role, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'admin', ?6, ?6)",
        )
        .bind(id.to_string())
        .bind(&admin.email)
        .bind(&admin.username)
        .bind(&admin.display_name)
        .bind(&admin.password_hash)
        .bind(now)
        .execute(&mut *tx)
        .await;
        if let Err(sqlx::Error::Database(db)) = &user_res {
            if db.is_unique_violation() {
                return Err(DomainError::Conflict(
                    "Email oder Benutzername bereits vergeben".into(),
                ));
            }
        }
        user_res.map_err(backend)?;

        // Server-Einstellungen anlegen (id = 1 erzwingt Einmaligkeit).
        let settings_res = sqlx::query(
            "INSERT INTO server_settings (id, server_name, registration_open, setup_completed_at) \
             VALUES (1, ?1, ?2, ?3)",
        )
        .bind(&settings.server_name)
        .bind(i64::from(settings.registration_open))
        .bind(now)
        .execute(&mut *tx)
        .await;
        if let Err(sqlx::Error::Database(db)) = &settings_res {
            if db.is_unique_violation() {
                // tx wird beim Drop zurückgerollt.
                return Err(DomainError::Conflict("Server ist bereits eingerichtet".into()));
            }
        }
        settings_res.map_err(backend)?;

        tx.commit().await.map_err(backend)?;

        Ok(User {
            id,
            email: admin.email,
            username: admin.username,
            display_name: admin.display_name,
            password_hash: admin.password_hash,
            role: "admin".to_string(),
            created_at: now,
            updated_at: now,
        })
    }
}

#[async_trait]
impl Store for SqliteStore {
    async fn health(&self) -> Result<(), DomainError> {
        sqlx::query("SELECT 1")
            .execute(&self.reader)
            .await
            .map_err(backend)?;
        Ok(())
    }
}
