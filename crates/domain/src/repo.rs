//! Repository-Traits — der Austauschpunkt zwischen Geschäftslogik und
//! Speicher-Backend. `storage-sqlite` implementiert sie jetzt; ein späteres
//! `storage-postgres` kann sie mit identischen Signaturen implementieren, ohne
//! dass die Server-Handler sich ändern.

use async_trait::async_trait;
use modo_protocol::{ChannelId, MessageId, SessionId, UserId};

use crate::chat::{Channel, ChannelMember, Message, NewChannel, NewMessage};
use crate::entity::{Millis, NewServerSettings, NewSession, NewUser, ServerSettings, Session, User};
use crate::error::DomainError;

#[async_trait]
pub trait UserRepo: Send + Sync {
    async fn create_user(&self, new: NewUser) -> Result<User, DomainError>;
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError>;
    /// Sucht per Email **oder** Benutzername (für Login).
    async fn find_by_login(&self, login: &str) -> Result<Option<User>, DomainError>;
    /// Alle Workspace-Nutzer (für den Mitglieder-Picker), nach Benutzername sortiert.
    async fn list_users(&self) -> Result<Vec<User>, DomainError>;
}

#[async_trait]
pub trait SessionRepo: Send + Sync {
    async fn create_session(&self, new: NewSession) -> Result<Session, DomainError>;
    async fn find_by_access_hash(&self, hash: &str) -> Result<Option<Session>, DomainError>;
    async fn find_by_refresh_hash(&self, hash: &str) -> Result<Option<Session>, DomainError>;
    /// Rotiert die Token-Hashes und verlängert die Gültigkeit (beim Refresh).
    async fn rotate(
        &self,
        id: SessionId,
        access_token_hash: &str,
        refresh_token_hash: &str,
        access_expires_at: Millis,
        refresh_expires_at: Millis,
        now: Millis,
    ) -> Result<(), DomainError>;
    async fn revoke(&self, id: SessionId, now: Millis) -> Result<(), DomainError>;
    async fn touch(&self, id: SessionId, now: Millis) -> Result<(), DomainError>;
}

#[async_trait]
pub trait ChannelRepo: Send + Sync {
    async fn create_channel(&self, new: NewChannel) -> Result<Channel, DomainError>;
    async fn get_channel(&self, id: ChannelId) -> Result<Option<Channel>, DomainError>;
    /// Öffentliche (nicht-private, nicht-archivierte) Channels — für den
    /// „Beitreten"-Browser.
    async fn list_public_channels(&self) -> Result<Vec<Channel>, DomainError>;
    /// Channels, in denen `user_id` Mitglied ist — die Sidebar-Liste.
    async fn list_channels_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<Channel>, DomainError>;
    /// Fügt einen Nutzer einem Channel hinzu (idempotent).
    async fn add_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
        role: &str,
        now: Millis,
    ) -> Result<(), DomainError>;
    /// Entfernt einen Nutzer aus einem Channel (idempotent).
    async fn remove_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Result<(), DomainError>;
    /// Mitglieder eines Channels (Join mit `users`), nach Benutzername sortiert.
    async fn list_members(
        &self,
        channel_id: ChannelId,
    ) -> Result<Vec<ChannelMember>, DomainError>;
    /// Ob `user_id` Mitglied von `channel_id` ist (Autorisierungs-Check).
    async fn is_member(
        &self,
        channel_id: ChannelId,
        user_id: UserId,
    ) -> Result<bool, DomainError>;
}

#[async_trait]
pub trait MessageRepo: Send + Sync {
    /// Persistiert eine Nachricht und vergibt dabei atomar die nächste
    /// `seq`-Nummer des Channels.
    async fn insert_message(&self, new: NewMessage) -> Result<Message, DomainError>;

    /// Lädt bis zu `limit` Nachrichten eines Channels, optional vor dem Cursor
    /// `before` (Message-ID), aufsteigend nach `seq` sortiert.
    async fn page_before(
        &self,
        channel_id: ChannelId,
        before: Option<MessageId>,
        limit: i64,
    ) -> Result<Vec<Message>, DomainError>;

    /// Ändert den Text einer Nachricht (nur durch den Autor). Liefert die
    /// aktualisierte Nachricht oder [`DomainError::NotFound`], wenn sie nicht
    /// existiert, bereits gelöscht ist oder der Nutzer nicht der Autor ist.
    async fn edit_message(
        &self,
        id: MessageId,
        author_id: UserId,
        new_body: &str,
        now: Millis,
    ) -> Result<Message, DomainError>;

    /// Löscht eine Nachricht weich (nur durch den Autor). Liefert die
    /// Channel-ID für den Broadcast.
    async fn delete_message(
        &self,
        id: MessageId,
        author_id: UserId,
        now: Millis,
    ) -> Result<ChannelId, DomainError>;

    /// Lädt die Antworten eines Threads (aufsteigend nach `seq`).
    async fn get_thread(
        &self,
        parent_id: MessageId,
        limit: i64,
    ) -> Result<Vec<Message>, DomainError>;
}

#[async_trait]
pub trait SettingsRepo: Send + Sync {
    /// Liefert die Server-Einstellungen, falls die Ersteinrichtung abgeschlossen
    /// ist — sonst `None`.
    async fn get_settings(&self) -> Result<Option<ServerSettings>, DomainError>;

    /// Schließt die Ersteinrichtung **atomar** ab: legt den ersten Admin-Account
    /// (`role = "admin"`) **und** die Server-Einstellungen in einer Transaktion
    /// an und liefert den erzeugten Admin-Nutzer.
    ///
    /// Liefert [`DomainError::Conflict`], wenn der Server bereits eingerichtet ist
    /// (Einstellungen existieren) oder Email/Benutzername vergeben sind.
    async fn initialize_server(
        &self,
        admin: NewUser,
        settings: NewServerSettings,
    ) -> Result<User, DomainError>;
}

/// Gesamtschnittstelle des Speichers — Handler hängen nur hiervon ab.
#[async_trait]
pub trait Store: UserRepo + SessionRepo + ChannelRepo + MessageRepo + SettingsRepo {
    /// Leichter Verfügbarkeits-Check (für `/readyz`).
    async fn health(&self) -> Result<(), DomainError>;
}
