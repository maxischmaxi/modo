//! # modo-domain
//!
//! Server-seitige Domänen-Entitäten, Fehler und Repository-Traits — ohne
//! Abhängigkeit von einem konkreten DB-Backend oder Web-Framework. Die
//! Geschäftslogik des Servers hängt nur hiervon ab; `storage-sqlite` (und
//! später `storage-postgres`) liefern die Implementierungen.

pub mod chat;
pub mod entity;
pub mod error;
pub mod repo;

pub use chat::{Channel, ChannelMember, Message, NewChannel, NewMessage};
pub use entity::{
    Millis, NewServerSettings, NewSession, NewUser, ServerSettings, Session, User,
};
pub use error::DomainError;
pub use repo::{ChannelRepo, MessageRepo, SessionRepo, SettingsRepo, Store, UserRepo};
