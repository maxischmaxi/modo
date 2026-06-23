//! # modo-client-core
//!
//! Plattformunabhängige Client-Logik: Verbindung zu einem modo-Server (REST-
//! Login + WebSocket-Echtzeit), entkoppelt von der UI. **Kennt weder SDL noch
//! UI** und exponiert **keine** `tokio`-Typen nach außen.
//!
//! Architektur: ein dedizierter Netzwerk-Thread mit eigener tokio-Runtime treibt
//! die Async-Arbeit. Die UI spricht den Core nur über die schmale Fassade an:
//!
//! ```text
//! UI  --dispatch(Command)-->  [tokio mpsc]  -->  Netzwerk-Thread
//! UI  <--poll_events()------  [crossbeam]   <--  Netzwerk-Thread
//! ```
//!
//! `poll_events` ist nicht-blockierend → die UI bleibt bei 60fps responsiv.
//! Dieser Schnitt ist der Schlüssel für den späteren Mobile-Port: derselbe Core
//! wird unverändert weiterverwendet, nur die UI wird ausgetauscht.

use crossbeam_channel::Receiver;
use tokio::sync::mpsc::UnboundedSender;

use modo_protocol::{ChannelDto, ChannelId, MessageDto, MessageId, UserDto};

mod net;

/// Befehle, die die UI an den Core schickt.
#[derive(Debug, Clone)]
pub enum Command {
    /// Mit einem Server verbinden und anmelden.
    Connect {
        base_url: String,
        login: String,
        password: String,
    },
    /// Channel-Liste laden.
    LoadChannels,
    /// Einen Channel öffnen: Verlauf laden + live abonnieren.
    OpenChannel(ChannelId),
    /// Eine Nachricht senden.
    SendMessage { channel_id: ChannelId, body: String },
    /// Netzwerk-Thread beenden.
    Shutdown,
}

/// Ereignisse vom Core an die UI.
#[derive(Debug, Clone)]
pub enum CoreEvent {
    Connecting,
    Connected {
        user: UserDto,
    },
    ConnectFailed {
        error: String,
    },
    Disconnected,
    Channels(Vec<ChannelDto>),
    History {
        channel_id: ChannelId,
        messages: Vec<MessageDto>,
    },
    MessageCreated(MessageDto),
    MessageUpdated {
        message_id: MessageId,
        channel_id: ChannelId,
        body: String,
        edited_at: i64,
    },
    MessageDeleted {
        message_id: MessageId,
        channel_id: ChannelId,
    },
    /// Nicht-fataler Hinweis/Fehler für die UI.
    Error(String),
}

/// Synchron benutzbare Fassade für die UI.
pub struct ClientCore {
    cmd_tx: UnboundedSender<Command>,
    event_rx: Receiver<CoreEvent>,
    _net: std::thread::JoinHandle<()>,
}

impl ClientCore {
    #[must_use]
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel::<Command>();
        let (event_tx, event_rx) = crossbeam_channel::unbounded::<CoreEvent>();

        let net = std::thread::Builder::new()
            .name("modo-net".to_string())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(net::run(cmd_rx, event_tx)),
                    Err(e) => {
                        let _ = event_tx.send(CoreEvent::Error(format!("Runtime-Fehler: {e}")));
                    }
                }
            })
            .expect("Netzwerk-Thread konnte nicht gestartet werden");

        Self {
            cmd_tx,
            event_rx,
            _net: net,
        }
    }

    /// Nimmt einen Befehl entgegen (nicht-blockierend).
    pub fn dispatch(&self, command: Command) {
        let _ = self.cmd_tx.send(command);
    }

    /// Holt alle seit dem letzten Aufruf angefallenen Ereignisse ab
    /// (nicht-blockierend).
    pub fn poll_events(&self) -> Vec<CoreEvent> {
        self.event_rx.try_iter().collect()
    }
}

impl Default for ClientCore {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ClientCore {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(Command::Shutdown);
    }
}
