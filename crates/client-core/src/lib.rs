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

use crossbeam_channel::{Receiver, Sender};
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use modo_protocol::{
    ChannelDto, ChannelId, ChannelMemberDto, MessageDto, MessageId, UserDto, UserId,
};

mod cache;
mod net;

/// Befehle, die die UI an den Core schickt.
#[derive(Debug, Clone)]
pub enum Command {
    /// Server-Status abfragen (vor dem Login, unauthentifiziert), um zwischen
    /// Einrichtungs- und Login-Screen zu entscheiden.
    ProbeServer { base_url: String },
    /// Ersteinrichtung: ersten Admin-Account anlegen und direkt verbinden.
    SetupServer {
        base_url: String,
        server_name: String,
        email: String,
        username: String,
        password: String,
        display_name: Option<String>,
        registration_open: bool,
    },
    /// Mit einem Server verbinden und anmelden.
    Connect {
        base_url: String,
        login: String,
        password: String,
    },
    /// Sitzung aus gespeichertem Refresh-Token wiederherstellen (App-Start), ohne
    /// dass der Nutzer Anmeldedaten eingeben muss.
    RestoreSession {
        base_url: String,
        refresh_token: String,
    },
    /// Channel-Liste laden (Channels, in denen man Mitglied ist).
    LoadChannels,
    /// Einen Channel öffnen: Verlauf laden + live abonnieren.
    OpenChannel(ChannelId),
    /// Ältere Nachrichten eines Channels nachladen (Scroll-up) — vom Server vor
    /// dem `before`-Cursor; das Ergebnis wird auch in den Cache gemergt.
    LoadOlder {
        channel_id: ChannelId,
        before: MessageId,
    },
    /// Eine Nachricht senden. `client_msg_id` wird von der UI erzeugt (UUID v7),
    /// dient der Server-Idempotenz und erlaubt der UI, die optimistisch gezeigte
    /// Nachricht später via [`CoreEvent::MessageAck`] zu bestätigen.
    SendMessage {
        channel_id: ChannelId,
        body: String,
        client_msg_id: Uuid,
    },
    /// Einen neuen Channel anlegen (man wird automatisch Owner/Mitglied).
    CreateChannel {
        name: String,
        topic: Option<String>,
        is_private: bool,
    },
    /// Einem öffentlichen Channel beitreten.
    JoinChannel(ChannelId),
    /// Öffentliche Channels zum Beitreten laden.
    LoadBrowse,
    /// Mitglieder eines Channels laden.
    LoadMembers(ChannelId),
    /// Einen Workspace-Nutzer zu einem Channel hinzufügen (einladen).
    AddMember { channel_id: ChannelId, user_id: UserId },
    /// Ein Mitglied aus einem Channel entfernen.
    RemoveMember { channel_id: ChannelId, user_id: UserId },
    /// Alle Workspace-Nutzer laden (für den Mitglieder-Picker).
    LoadUsers,

    /// Einen Call in einem Channel/DM **starten** oder (falls schon einer läuft)
    /// beitreten. `video` = mit Kamera. Holt ein LiveKit-Token vom Server und
    /// meldet es via [`CoreEvent::CallTokenReady`] (die Media-Schicht verbindet
    /// sich dann zum Raum). Der Server feuert dabei Banner-/Klingel-Broadcasts.
    StartCall { channel_id: ChannelId, video: bool },
    /// Einem laufenden Channel-Call **beitreten** (Banner-Klick, ohne Kamera).
    JoinCall { channel_id: ChannelId },
    /// Einen eingehenden DM-Call **annehmen**.
    AcceptCall { channel_id: ChannelId, video: bool },
    /// Einen eingehenden DM-Call **ablehnen** (benachrichtigt den Anrufer).
    DeclineCall { channel_id: ChannelId },
    /// Den aktiven Call **verlassen** / auflegen.
    LeaveCall { channel_id: ChannelId },

    /// Netzwerk-Thread beenden.
    Shutdown,
}

/// Ereignisse vom Core an die UI.
#[derive(Debug, Clone)]
pub enum CoreEvent {
    Connecting,
    /// Ergebnis von [`Command::ProbeServer`]: Server erreichbar, Status bekannt.
    ServerProbed {
        base_url: String,
        server_name: Option<String>,
        setup_complete: bool,
        registration_open: bool,
    },
    /// Server-Status konnte nicht abgefragt werden (URL falsch, offline …).
    ProbeFailed {
        error: String,
    },
    Connected {
        user: UserDto,
    },
    ConnectFailed {
        error: String,
    },
    /// Frischer Refresh-Token nach Login/Rotation — vom Client **sofort**
    /// persistent zu speichern, da der vorherige serverseitig entwertet ist.
    SessionPersist {
        base_url: String,
        refresh_token: String,
    },
    /// Gespeicherte Sitzung ist endgültig ungültig (Refresh-Token abgelaufen oder
    /// widerrufen). Der Client soll den Token verwerfen und neu anmelden lassen.
    SessionInvalid {
        base_url: String,
    },
    Disconnected,
    Channels(Vec<ChannelDto>),
    /// Startup-Hydration aus dem Cache: Sidebar + (falls vorhanden) der zuletzt
    /// offene Channel, der wiederhergestellt werden soll. Bewusst getrennt von
    /// [`CoreEvent::Channels`] (Netzwerk), damit der Start den **letzten** Channel
    /// öffnet statt automatisch den ersten.
    Hydrated {
        channels: Vec<ChannelDto>,
        last_channel: Option<ChannelId>,
    },
    /// Ein soeben angelegter Channel — die UI öffnet ihn direkt.
    ChannelCreated(ChannelDto),
    /// Erfolgreich einem Channel beigetreten — die UI lädt die Sidebar neu und
    /// öffnet ihn.
    JoinedChannel(ChannelId),
    /// Öffentliche Channels (Antwort auf [`Command::LoadBrowse`]).
    BrowseChannels(Vec<ChannelDto>),
    /// Mitglieder eines Channels (Antwort auf Lade-/Hinzufügen-/Entfernen-Befehle).
    Members {
        channel_id: ChannelId,
        members: Vec<ChannelMemberDto>,
    },
    /// Alle Workspace-Nutzer (Antwort auf [`Command::LoadUsers`]).
    Users(Vec<UserDto>),
    /// Nachrichten eines Channels für die UI. `from_cache = true` ist die
    /// **sofortige** Antwort aus dem lokalen Cache (beim Öffnen), `false` die
    /// reconciliierte Fassung nach dem Server-Abgleich.
    ChannelMessages {
        channel_id: ChannelId,
        messages: Vec<MessageDto>,
        from_cache: bool,
    },
    /// Ältere Nachrichten (Antwort auf [`Command::LoadOlder`]) zum Voranstellen
    /// am Anfang der aktuellen Liste. `has_more` ist `false`, wenn der Server-
    /// Verlauf erschöpft ist.
    OlderMessages {
        channel_id: ChannelId,
        messages: Vec<MessageDto>,
        has_more: bool,
    },
    MessageCreated(MessageDto),
    /// Server hat eine zuvor gesendete Nachricht angenommen: ordnet die
    /// client-seitige `client_msg_id` der endgültigen `message_id` zu.
    MessageAck {
        client_msg_id: Uuid,
        message_id: MessageId,
        seq: u64,
    },
    /// Server hat eine gesendete Nachricht abgelehnt (referenziert über
    /// `client_msg_id`); die UI kann die optimistische Nachricht markieren.
    MessageFailed {
        client_msg_id: Uuid,
        error: String,
    },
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
    /// LiveKit-Token bereit — die Media-Schicht verbindet sich nun zum Raum.
    /// `video` = ob mit Kamera gestartet werden soll.
    CallTokenReady {
        channel_id: ChannelId,
        livekit_url: String,
        token: String,
        video: bool,
    },
    /// Token-Beschaffung fehlgeschlagen (z. B. Gegenseite besetzt → 409, oder
    /// Anrufe deaktiviert).
    CallTokenFailed {
        channel_id: ChannelId,
        error: String,
    },
    /// Instanzweite Presence: ein Nutzer ist gerade in **irgendeinem** Call
    /// ("busy") bzw. wieder frei. Speist die Sidebar-Anzeige und das Anruf-Sperren.
    PresenceChanged {
        user_id: UserId,
        in_call: bool,
    },
    /// Call-Status eines Channels/DMs (für „Anruf beitreten"-Banner + grünes
    /// Sidebar-Icon). `active = false` bedeutet, dass der Call beendet wurde.
    ChannelCallState {
        channel_id: ChannelId,
        active: bool,
        participant_count: u32,
    },
    /// Eingehender DM-Call: beim Empfänger klingeln + Annehmen/Ablehnen-Dialog.
    IncomingCall {
        channel_id: ChannelId,
        from_user_id: UserId,
        video: bool,
    },
    /// Nicht-fataler Hinweis/Fehler für die UI.
    Error(String),
}

/// Synchron benutzbare Fassade für die UI.
pub struct ClientCore {
    cmd_tx: UnboundedSender<Command>,
    event_rx: Receiver<CoreEvent>,
    cache_tx: Sender<cache::CacheRequest>,
    _net: std::thread::JoinHandle<()>,
    _cache: std::thread::JoinHandle<()>,
}

impl ClientCore {
    #[must_use]
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel::<Command>();
        let (event_tx, event_rx) = crossbeam_channel::unbounded::<CoreEvent>();
        let (cache_tx, cache_rx) = crossbeam_channel::unbounded::<cache::CacheRequest>();

        // Cache-Thread: besitzt die SQLite-Connection exklusiv (synchron, eigener
        // Thread, damit Bulk-Writes nie die WebSocket-Tasks des Netzwerk-Threads
        // blockieren). Teilt sich `event_tx` mit dem Netzwerk-Thread.
        let cache_event_tx = event_tx.clone();
        let cache = std::thread::Builder::new()
            .name("modo-cache".to_string())
            .spawn(move || cache::run(cache_rx, cache_event_tx))
            .expect("Cache-Thread konnte nicht gestartet werden");

        let net_cache_tx = cache_tx.clone();
        let net = std::thread::Builder::new()
            .name("modo-net".to_string())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt.block_on(net::run(cmd_rx, event_tx, net_cache_tx)),
                    Err(e) => {
                        let _ = event_tx.send(CoreEvent::Error(format!("Runtime-Fehler: {e}")));
                    }
                }
            })
            .expect("Netzwerk-Thread konnte nicht gestartet werden");

        Self {
            cmd_tx,
            event_rx,
            cache_tx,
            _net: net,
            _cache: cache,
        }
    }

    /// Nimmt einen Befehl entgegen (nicht-blockierend).
    pub fn dispatch(&self, command: Command) {
        let _ = self.cmd_tx.send(command);
    }

    /// Fordert den Verlauf eines Channels **sofort** aus dem lokalen Cache an
    /// (Antwort als [`CoreEvent::ChannelMessages`] mit `from_cache = true`).
    /// Geht direkt an den Cache-Thread — ein laufender Netzwerk-Call darf den
    /// Channel-Wechsel nicht verzögern.
    pub fn load_channel_from_cache(&self, channel_id: ChannelId) {
        let _ = self.cache_tx.send(cache::CacheRequest::LoadChannel { channel_id });
    }

    /// Hydriert beim App-Start die Sidebar des zuletzt genutzten Servers **aus dem
    /// Cache**, bevor das Netzwerk antwortet. Öffnet die Server-DB und stößt die
    /// Hydration an (beides direkt am Cache-Thread, am Netzwerk-Thread vorbei).
    pub fn hydrate_from_cache(&self, base_url: String) {
        let _ = self.cache_tx.send(cache::CacheRequest::Open { base_url });
        let _ = self.cache_tx.send(cache::CacheRequest::Hydrate);
    }

    /// Merkt sich den zuletzt geöffneten Channel (persistiert im Cache), damit der
    /// nächste App-Start ihn wiederherstellt statt automatisch den ersten zu öffnen.
    pub fn set_last_channel(&self, channel_id: ChannelId) {
        let _ = self
            .cache_tx
            .send(cache::CacheRequest::SetLastChannel(channel_id));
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
        let _ = self.cache_tx.send(cache::CacheRequest::Shutdown);
    }
}
