//! Stark typisierte ID-Newtypes über [`uuid::Uuid`] (v7 → chronologisch sortierbar,
//! eignet sich gleichzeitig als Pagination-Cursor).
//!
//! Newtypes verhindern, dass server- und clientseitig verschiedene ID-Arten
//! verwechselt werden (z. B. eine `ChannelId` an einer `MessageId`-Stelle).

use core::fmt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            /// Erzeugt eine neue, zeitlich sortierbare ID (UUID v7).
            #[must_use]
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            #[must_use]
            pub const fn from_uuid(u: Uuid) -> Self {
                Self(u)
            }

            #[must_use]
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl core::str::FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(s)?))
            }
        }

        impl From<Uuid> for $name {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }
    };
}

id_newtype!(
    /// Eindeutige Benutzer-ID (pro Server-Workspace).
    UserId
);
id_newtype!(
    /// Eindeutige Channel-ID (auch DMs sind Channels mit `kind = "dm"`).
    ChannelId
);
id_newtype!(
    /// Eindeutige Nachrichten-ID. Da UUID v7 chronologisch ist, dient sie auch
    /// als Cursor für die Verlaufs-Pagination.
    MessageId
);
id_newtype!(
    /// Eindeutige Anhang-/Datei-ID.
    AttachmentId
);
id_newtype!(
    /// Eindeutige Session-ID (server-seitiges Token-Bündel).
    SessionId
);
