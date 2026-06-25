//! # modo-client-media
//!
//! Kapselt das **LiveKit-Rust-SDK** (libwebrtc) hinter einer schmalen Fassade.
//! Übernimmt den eigentlichen Medientransport: Mikrofon-Aufnahme und
//! Lautsprecher-Wiedergabe inkl. Echo-Unterdrückung (`PlatformAudio`/WebRTC-ADM),
//! Codecs/NAT-Traversal über die SFU sowie den Empfang entfernter Video-Tracks,
//! die als RGBA-Frames in einen geteilten [`VideoFrameBuffer`] geschrieben werden.
//!
//! Diese Crate ist **bewusst** getrennt von `client-core`: nur sie zieht die
//! schwere native libwebrtc-Abhängigkeit. `client-core` bleibt davon frei und
//! damit plattformunabhängig (Mobile-Port). Die Desktop-App verdrahtet beide:
//! sie holt das LiveKit-Token über `client-core` (Signalisierung) und reicht es
//! an die [`MediaEngine`] dieser Crate.
//!
//! Video-Frames laufen **nicht** über den Event-Strom (zu groß/zu häufig),
//! sondern über den geteilten „latest-wins"-[`VideoFrameBuffer`], den die UI pro
//! Render-Frame lockt und ausliest.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crossbeam_channel::{Receiver, Sender};
use tokio::sync::mpsc::UnboundedSender;

mod engine;

/// Steuerbefehl an die Media-Engine (vom UI-Thread, nicht-blockierend).
#[derive(Debug, Clone)]
pub enum MediaCommand {
    /// Mit einem LiveKit-Raum verbinden (Token vom Server). `video` = Kamera an.
    Connect {
        url: String,
        token: String,
        video: bool,
    },
    /// Den Raum verlassen (Auflegen).
    Disconnect,
    /// Mikrofon stummschalten/aktivieren.
    SetMicEnabled(bool),
    /// Kamera ein-/ausschalten.
    SetCameraEnabled(bool),
    /// Engine-Thread beenden.
    Shutdown,
}

/// Ereignis von der Media-Engine an die UI (über `poll_events`).
#[derive(Debug, Clone)]
pub enum MediaEvent {
    /// Erfolgreich mit dem Raum verbunden.
    Connected,
    /// Vom Raum getrennt (lokal oder serverseitig).
    Disconnected,
    /// Verbindungs-/Medienfehler.
    Failed(String),
    /// Aktuelle Teilnehmerliste des Calls (für Kacheln/Indikatoren).
    Participants(Vec<ParticipantInfo>),
}

/// Zustand eines entfernten Call-Teilnehmers (für die Kachel-Ansicht).
#[derive(Debug, Clone)]
pub struct ParticipantInfo {
    /// LiveKit-Identity = `UserId` als String (zum Auflösen von Name/Avatar).
    pub identity: String,
    /// Anzeigename laut LiveKit (Fallback: Identity).
    pub name: String,
    /// Ob der Teilnehmer einen (abonnierten) Video-Track sendet.
    pub has_video: bool,
    /// Ob das Mikrofon des Teilnehmers stummgeschaltet ist.
    pub mic_muted: bool,
    /// Ob der Teilnehmer gerade spricht (aktiver Sprecher).
    pub speaking: bool,
}

/// Ein neuestes („latest-wins") RGBA-Frame eines Tracks.
struct FrameSlot {
    width: u32,
    height: u32,
    /// Monoton steigend pro neuem Frame — die UI erkennt daran neue Frames und
    /// vermeidet redundante Textur-Uploads.
    generation: u64,
    rgba: Vec<u8>,
}

/// Geteilter, lock-armer Frame-Puffer: pro Track-Key das **neueste** RGBA-Frame
/// (ältere werden verworfen). Der Media-Thread schreibt, die UI liest pro Render.
#[derive(Clone, Default)]
pub struct VideoFrameBuffer {
    inner: Arc<Mutex<HashMap<String, FrameSlot>>>,
}

impl VideoFrameBuffer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Schreibt das neueste RGBA-Frame für `key` (überschreibt das vorherige).
    pub(crate) fn write_rgba(&self, key: &str, width: u32, height: u32, rgba: Vec<u8>) {
        let mut map = self.inner.lock().unwrap();
        let slot = map.entry(key.to_string()).or_insert(FrameSlot {
            width: 0,
            height: 0,
            generation: 0,
            rgba: Vec::new(),
        });
        slot.width = width;
        slot.height = height;
        slot.generation = slot.generation.wrapping_add(1);
        slot.rgba = rgba;
    }

    /// Entfernt das Frame eines Tracks (Track beendet/Teilnehmer weg).
    pub(crate) fn remove(&self, key: &str) {
        self.inner.lock().unwrap().remove(key);
    }

    /// Leert alle Frames (beim Verlassen des Calls).
    pub(crate) fn clear(&self) {
        self.inner.lock().unwrap().clear();
    }

    /// Liest das neueste Frame für `key` **nur wenn** sich seine `generation` von
    /// `last_gen` unterscheidet. Kopiert in `buf` (wiederverwendbar) und liefert
    /// `(generation, width, height)` — sonst `None` (kein neues Frame).
    pub fn read_into(&self, key: &str, last_gen: u64, buf: &mut Vec<u8>) -> Option<(u64, u32, u32)> {
        let map = self.inner.lock().unwrap();
        let slot = map.get(key)?;
        if slot.generation == last_gen {
            return None;
        }
        buf.clear();
        buf.extend_from_slice(&slot.rgba);
        Some((slot.generation, slot.width, slot.height))
    }

    /// Liest das neueste Frame für `key` **bedingungslos** (kopiert immer, falls
    /// vorhanden). Für UIs, die jedes Frame neu zeichnen und die
    /// Upload-Deduplizierung dem Renderer (via `generation`) überlassen.
    pub fn read_latest(&self, key: &str, buf: &mut Vec<u8>) -> Option<(u64, u32, u32)> {
        let map = self.inner.lock().unwrap();
        let slot = map.get(key)?;
        buf.clear();
        buf.extend_from_slice(&slot.rgba);
        Some((slot.generation, slot.width, slot.height))
    }

    /// Alle aktuell vorhandenen Track-Keys (Teilnehmer-Identities mit Video).
    #[must_use]
    pub fn keys(&self) -> Vec<String> {
        self.inner.lock().unwrap().keys().cloned().collect()
    }
}

/// Fassade über den Media-Worker-Thread (eigene Multi-Thread-tokio-Runtime für
/// libwebrtc). Synchron benutzbar von der UI.
pub struct MediaEngine {
    cmd_tx: UnboundedSender<MediaCommand>,
    event_rx: Receiver<MediaEvent>,
    frames: VideoFrameBuffer,
    _worker: std::thread::JoinHandle<()>,
}

impl MediaEngine {
    #[must_use]
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel::<MediaCommand>();
        let (event_tx, event_rx): (Sender<MediaEvent>, Receiver<MediaEvent>) =
            crossbeam_channel::unbounded();
        let frames = VideoFrameBuffer::new();
        let worker_frames = frames.clone();
        let worker = std::thread::Builder::new()
            .name("modo-media".to_string())
            .spawn(move || engine::run_worker(cmd_rx, event_tx, worker_frames))
            .expect("Media-Thread konnte nicht gestartet werden");
        Self {
            cmd_tx,
            event_rx,
            frames,
            _worker: worker,
        }
    }

    /// Handle auf den geteilten Frame-Puffer (für die Video-Kacheln der UI).
    #[must_use]
    pub fn frames(&self) -> VideoFrameBuffer {
        self.frames.clone()
    }

    /// Schickt einen Steuerbefehl (nicht-blockierend).
    pub fn send(&self, cmd: MediaCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Holt alle seit dem letzten Aufruf angefallenen Media-Events ab
    /// (nicht-blockierend).
    pub fn poll_events(&self) -> Vec<MediaEvent> {
        self.event_rx.try_iter().collect()
    }
}

impl Default for MediaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MediaEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(MediaCommand::Shutdown);
    }
}
