//! modo Desktop-Client — M5 (Server-Ersteinrichtung + gestufter Login).
//!
//! Flow: **Server-Screen** (URL) → Client fragt `GET /server/info` → der Server
//! entscheidet: ist er noch nicht eingerichtet, erscheint der **Setup-Screen**
//! (ersten Admin anlegen), sonst der **Login-Screen**. Nach Verbindung folgt der
//! Chat. Verbindung/Async läuft in `modo-client-core`; bekannte Server werden
//! über `modo-client-platform` persistiert.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use modo_client_core::{ClientCore, Command, CoreEvent};
use modo_client_media::{MediaCommand, MediaEngine, MediaEvent, ParticipantInfo, VideoFrameBuffer};
use modo_client_platform::{
    clear_refresh_token, load_prefs, load_refresh_token, load_servers, open_url, save_prefs,
    save_refresh_token, upsert_server, ServerEntry, UiPrefs,
};
use modo_client_ui::{
    build_message, build_tokens, composer_content_height, draw_tooltips, Appearance, App, Composer,
    Cursor, Dialog, DragState, EffectiveMode, Fill, FontChoice, FrameInput, Highlighter, Icon,
    ItemStatus, Key, MessageLayout, Mode, MsgTheme, Rect, Renderer, Scheme, TextField, Typography,
    Ui, UiState,
};
use modo_protocol::{
    ChannelDto, ChannelId, ChannelKind, ChannelMemberDto, MessageDto, MessageId, UserDto, UserId,
};

// Alle Farben kommen jetzt aus den Token (`r.tokens()`); die Textgrößen aus der
// Typografie (`r.typography()`). Hier verbleiben nur Geometrie-Konstanten.
const RAIL_W: f32 = 64.0;
/// Sidebar-Breite (Channel-Pane): per Drag zwischen Min/Max verstellbar und
/// in `prefs.json` gemerkt.
const SIDEBAR_MIN: f32 = 160.0;
const SIDEBAR_MAX: f32 = 480.0;
const SIDEBAR_DEFAULT: f32 = 220.0;
/// Trefferbreite des vertikalen Zieh-Griffs an der Sidebar-Kante (logische px).
const HANDLE_HIT: f32 = 6.0;
const HEADER_H: f32 = 44.0;
/// Höhe der Formatier-Toolbar über dem Composer.
const TOOLBAR_H: f32 = 30.0;
/// Maximale Zeilenzahl, bevor der Composer intern scrollt.
const COMPOSER_MAX_LINES: usize = 8;
const PAD_X: f32 = 16.0;
/// Luft über dem ersten / unter dem letzten Nachrichten-Block.
const LIST_TOP_PAD: f32 = 8.0;
const LIST_BOTTOM_PAD: f32 = 12.0;
/// Abstand über einem neuen Autor-/Zeit-Block (Slack-Gruppierung).
const GROUP_GAP: f32 = 16.0;
/// Abstand über einer enggestapelten Folgenachricht derselben Gruppe.
const STACK_GAP: f32 = 3.0;
/// Abstand zwischen Autorzeile und Nachrichtenkörper.
const HEADER_GAP: f32 = 2.0;
/// Nachrichten desselben Autors innerhalb dieser Spanne werden gruppiert.
const GROUP_WINDOW_MS: i64 = 5 * 60 * 1000;
/// Maße des Tages-Separators (Linie mit zentrierter Datums-Badge).
const DAY_SEP_TOP_GAP: f32 = 14.0;
const DAY_SEP_H: f32 = 24.0;
const DAY_SEP_BELOW: f32 = 10.0;
/// Auto-hide-Scrollbar (dünner, ziehbarer Thumb am rechten Rand).
const SB_W: f32 = 6.0;
const SB_MARGIN: f32 = 3.0;
const SB_MIN_THUMB: f32 = 28.0;
const SB_FADE: f32 = 0.8;
const COMPOSER_ID: u64 = 5000;
/// ID-Basis der Toolbar-Buttons (5100..5110).
const TOOLBAR_ID: u64 = 5100;
/// Senden-Button (Slack-Stil) unten rechts in der Composer-Karte.
const SEND_ID: u64 = 5200;
const SEND_BTN_W: f32 = 96.0;
const SEND_BTN_H: f32 = 28.0;
/// Höhe der Senden-Zeile (Button samt Luft) — die unterste der drei Composer-Zeilen.
const SEND_ROW_H: f32 = 38.0;
const DRAG_ID: u64 = 6000;
const ADD_CHANNEL_ID: u64 = 8000;
const MEMBERS_BTN_ID: u64 = 8001;
/// Klickbare Gruppen-Header der Sidebar (Auf-/Zuklappen).
const CHANNELS_HEADER_ID: u64 = 8002;
const DMS_HEADER_ID: u64 = 8003;
/// „+" an der Direktnachrichten-Gruppe (vorerst ohne Funktion).
const DMS_ADD_ID: u64 = 8004;
/// Widget-ID des Schließen-Buttons (✕) im modalen Dialog.
const OVERLAY_ID: u64 = 7000;
/// Einstellungen-Button (Zahnrad) unten in der Server-Rail.
const SETTINGS_BTN_ID: u64 = 8005;
/// ID-Basis der vertikalen Settings-Tabs (7400..7406).
const SETTINGS_TAB_ID: u64 = 7400;
/// ID-Basis der Schriftart-Liste im Erscheinungsbild-Tab (7410..).
const SETTINGS_FONT_ID: u64 = 7410;
/// ID-Basis der Schriftgrößen-Presets (7420..).
const SETTINGS_SIZE_ID: u64 = 7420;
/// ID-Basis der Farbmodus-Buttons (7430..).
const SETTINGS_MODE_ID: u64 = 7430;
/// ID-Basis der Farbschema-Swatches (7440..).
const SETTINGS_SCHEME_ID: u64 = 7440;
const FORM_W: f32 = 380.0;

/// Höhe des „Anruf beitreten"-Banners über der Composer-Region.
const CALL_BANNER_H: f32 = 40.0;
/// Anruf-Buttons im Main-Header (Audio/Video starten).
const CALL_AUDIO_ID: u64 = 8100;
const CALL_VIDEO_ID: u64 = 8101;
/// „Beitreten"-Button im Anruf-Banner.
const JOIN_CALL_ID: u64 = 8102;
/// Steuer-Buttons der aktiven Anruf-Ansicht (Mute / Kamera / Auflegen).
const CALL_MIC_ID: u64 = 8110;
const CALL_CAM_ID: u64 = 8111;
const CALL_HANGUP_ID: u64 = 8112;
/// Buttons des eingehenden-Anruf-Dialogs (Annehmen / Ablehnen).
const INCOMING_ACCEPT_ID: u64 = 7600;
const INCOMING_DECLINE_ID: u64 = 7601;
/// Sekunden, nach denen ein unbeantworteter eingehender Anruf verstummt.
const INCOMING_TIMEOUT_SECS: f32 = 35.0;

fn clamp_sidebar(w: f32) -> f32 {
    w.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    /// Server auswählen/eingeben.
    Server,
    /// Gespeicherte Sitzung wird beim Start still wiederhergestellt.
    Restoring,
    /// Ersteinrichtung: Admin-Konto + Server-Einstellungen.
    Setup,
    /// Anmeldung an einem eingerichteten Server.
    Login,
    /// Chat-Oberfläche.
    Chat,
}

/// Modale Overlays über dem Chat (Channel anlegen / beitreten / Mitglieder /
/// Einstellungen).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    /// Neuen Channel anlegen.
    Create,
    /// Öffentlichen Channels beitreten.
    Browse,
    /// Mitglieder des aktuellen Channels verwalten (einladen/entfernen).
    Members,
    /// Einstellungen (vertikale Tabs; nur „Erscheinungsbild" funktional).
    Settings,
}

/// Vertikale Tabs des Einstellungen-Dialogs (Slack-Stil). Nur
/// [`SettingsTab::Appearance`] ist funktional; die übrigen sind Platzhalter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Availability,
    Notifications,
    Appearance,
    Messaging,
    Language,
    Accessibility,
    AudioVideo,
}

impl SettingsTab {
    const ALL: [SettingsTab; 7] = [
        SettingsTab::Availability,
        SettingsTab::Notifications,
        SettingsTab::Appearance,
        SettingsTab::Messaging,
        SettingsTab::Language,
        SettingsTab::Accessibility,
        SettingsTab::AudioVideo,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsTab::Availability => "Verfügbarkeit",
            SettingsTab::Notifications => "Benachrichtigungen",
            SettingsTab::Appearance => "Erscheinungsbild",
            SettingsTab::Messaging => "Nachrichten und Medien",
            SettingsTab::Language => "Sprache & Region",
            SettingsTab::Accessibility => "Barrierefreiheit",
            SettingsTab::AudioVideo => "Audio und Video",
        }
    }
}

struct Layout {
    width: f32,
    offsets: Vec<f32>,
    /// Render-Hinweise pro Nachricht (parallel zu `messages`).
    rows: Vec<RowMeta>,
}

/// Pro-Nachricht-Hinweise aus dem Layout-Pass für den Draw-Pass.
struct RowMeta {
    /// Erste Nachricht einer Autor-/Zeit-Gruppe → Autorzeile (Name + Uhrzeit) zeichnen.
    group_start: bool,
    /// Beschriftung eines Tages-Separators über dieser Nachricht (sonst `None`).
    day_label: Option<String>,
}

/// Ein geshaptes Nachrichten-Layout plus Staleness-Marker des Bodys (erkennt
/// Edits, ohne den Eintrag aktiv invalidieren zu müssen).
struct CachedLayout {
    ml: MessageLayout,
    body_hash: u64,
}

/// Obergrenze des Layout-Memos. Wird sie überschritten, wird der Memo verworfen
/// (selten; das aktuelle Fenster shaped beim nächsten `ensure_layout` neu).
const MAX_CACHED_LAYOUTS: usize = 4000;

/// Billiger Hash des Nachrichten-Bodys zur Staleness-Prüfung des Layout-Memos.
fn body_hash(body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut h);
    h.finish()
}

/// Stabiler Textur-Schlüssel je Teilnehmer-Identity (für `draw_video_frame`).
fn identity_key(identity: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    identity.hash(&mut h);
    h.finish()
}

/// Opacity einer noch nicht vom Server bestätigten („pending") Nachricht.
const PENDING_ALPHA: f32 = 0.8;
/// Einblend-Dauer (0 → `PENDING_ALPHA`) beim optimistischen Erscheinen (s).
const SEND_FADE_IN: f32 = 0.12;
/// Dauer des Übergangs auf volle Deckung (→ 1.0) nach der Bestätigung (s).
const SEND_CONFIRM: f32 = 0.25;

/// Weiche Ease-Kurve (Smoothstep) für `t ∈ [0,1]`.
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Löst den Farbmodus auf: `System` fragt das OS-Theme ab (Fallback Dunkel).
fn resolve_mode(mode: Mode, r: &dyn Renderer) -> EffectiveMode {
    match mode {
        Mode::Light => EffectiveMode::Light,
        Mode::Dark => EffectiveMode::Dark,
        Mode::System => match r.system_prefers_dark() {
            Some(false) => EffectiveMode::Light,
            _ => EffectiveMode::Dark,
        },
    }
}

/// Aktuelle Unix-Zeit in Millisekunden (lokale Schätzung für optimistische
/// Nachrichten; wird beim Reconcile durch den autoritativen Server-Wert ersetzt).
fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Deutsche Wochentags-/Monatsnamen für Tages-Separatoren (1-basiert indexiert).
const WEEKDAYS_DE: [&str; 7] = [
    "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag",
];
const MONTHS_DE: [&str; 12] = [
    "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober",
    "November", "Dezember",
];

/// Die lokale Zeitzone, einmalig ermittelt und prozessweit zwischengespeichert
/// (der OS-Lookup ist vergleichsweise teuer und wird je Frame/Nachricht gebraucht).
fn system_tz() -> jiff::tz::TimeZone {
    use std::sync::OnceLock;
    static TZ: OnceLock<jiff::tz::TimeZone> = OnceLock::new();
    TZ.get_or_init(jiff::tz::TimeZone::system).clone()
}

/// Unix-Millisekunden → zonenbehafteter Zeitpunkt in der **lokalen** Zeitzone.
fn local_zoned(ms: i64) -> jiff::Zoned {
    jiff::Timestamp::from_millisecond(ms)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(system_tz())
}

/// Lokale Uhrzeit `HH:MM` eines Zeitstempels.
fn fmt_time(ms: i64) -> String {
    let z = local_zoned(ms);
    format!("{:02}:{:02}", z.hour(), z.minute())
}

/// Liegen zwei Zeitstempel auf demselben lokalen Kalendertag?
fn same_local_day(a: i64, b: i64) -> bool {
    local_zoned(a).date() == local_zoned(b).date()
}

/// Beschriftung eines Tages-Separators relativ zu `now_ms`: „Heute" / „Gestern"
/// / „Mittwoch, 25. Juni 2026".
fn day_label(ms: i64, now_ms: i64) -> String {
    if same_local_day(ms, now_ms) {
        "Heute".to_string()
    } else if same_local_day(ms, now_ms - 86_400_000) {
        "Gestern".to_string()
    } else {
        let z = local_zoned(ms);
        let wd = z.weekday().to_monday_one_offset() as usize;
        let mo = z.month() as usize;
        let wname = WEEKDAYS_DE.get(wd.wrapping_sub(1)).copied().unwrap_or("");
        let mname = MONTHS_DE.get(mo.wrapping_sub(1)).copied().unwrap_or("");
        format!("{wname}, {}. {mname} {}", z.day(), z.year())
    }
}

/// Zustellphase einer optimistisch eingefügten eigenen Nachricht.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SendPhase {
    /// Blendet von 0 auf `PENDING_ALPHA` ein.
    FadeIn,
    /// Hält `PENDING_ALPHA`, wartet auf das Server-`Ack`.
    Waiting,
    /// Nach Bestätigung: weicher Übergang auf volle Deckung.
    Confirming,
    /// Server hat abgelehnt — bleibt gedimmt mit Hinweis „nicht zugestellt".
    Failed,
}

/// Animations-/Zustellzustand einer optimistisch gezeigten Nachricht. Fehlt ein
/// Eintrag in [`DesktopApp::pending`], gilt die Nachricht als voll bestätigt (1.0).
struct PendingMsg {
    opacity: f32,
    /// Fortschritt 0..1 innerhalb der aktuellen Phase.
    t: f32,
    /// Opacity zu Beginn der `Confirming`-Phase (für sprungfreies Ausblenden).
    start: f32,
    phase: SendPhase,
}

impl PendingMsg {
    fn new() -> Self {
        Self {
            opacity: 0.0,
            t: 0.0,
            start: 0.0,
            phase: SendPhase::FadeIn,
        }
    }

    /// Schreibt die Animation um `dt` Sekunden fort. Liefert `true`, sobald die
    /// Nachricht voll bestätigt und deckend ist (Eintrag kann entfernt werden).
    fn tick(&mut self, dt: f32) -> bool {
        match self.phase {
            SendPhase::FadeIn => {
                self.t = (self.t + dt / SEND_FADE_IN).min(1.0);
                self.opacity = smoothstep(self.t) * PENDING_ALPHA;
                if self.t >= 1.0 {
                    self.phase = SendPhase::Waiting;
                    self.opacity = PENDING_ALPHA;
                }
                false
            }
            SendPhase::Waiting | SendPhase::Failed => false,
            SendPhase::Confirming => {
                self.t = (self.t + dt / SEND_CONFIRM).min(1.0);
                self.opacity = self.start + smoothstep(self.t) * (1.0 - self.start);
                self.t >= 1.0
            }
        }
    }

    /// Wechselt in die Bestätigungs-Phase (Ease von der aktuellen Opacity auf 1.0).
    fn confirm(&mut self) {
        if self.phase != SendPhase::Confirming {
            self.start = self.opacity;
            self.t = 0.0;
            self.phase = SendPhase::Confirming;
        }
    }

    /// Markiert die Nachricht als fehlgeschlagen (bleibt gedimmt).
    fn fail(&mut self) {
        self.phase = SendPhase::Failed;
        self.opacity = PENDING_ALPHA;
    }
}

/// Eigener aktiver Call (verbunden mit LiveKit). `None` = in keinem Call.
struct ActiveCall {
    channel_id: ChannelId,
    mic_enabled: bool,
    camera_enabled: bool,
    /// Entfernte Teilnehmer (von der Media-Engine, für Kacheln/Indikatoren).
    participants: Vec<ParticipantInfo>,
}

/// Eingehender, noch nicht angenommener DM-Anruf (klingelt).
struct IncomingCall {
    channel_id: ChannelId,
    from_name: String,
    video: bool,
    /// `call_anim_t` beim Eintreffen (für den Timeout).
    since: f32,
}

struct DesktopApp {
    core: ClientCore,
    ui_state: UiState,
    screen: Screen,

    // Server-Auswahl
    url: TextField,
    known_servers: Vec<ServerEntry>,
    /// Normalisierte URL des aktuell geprüften Servers (für Setup/Login/Connect).
    base_url: String,
    /// Vom Server gemeldeter Name (nach erfolgreicher Einrichtung).
    server_name: Option<String>,

    // Setup
    setup_name: TextField,
    setup_email: TextField,
    setup_user: TextField,
    setup_pass: TextField,
    setup_registration_open: bool,

    // Login
    user: TextField,
    pass: TextField,

    // gemeinsam
    status: String,
    is_error: bool,
    focus_first: bool,

    // Chat
    my_id: Option<UserId>,
    channels: Vec<ChannelDto>,
    current: Option<ChannelId>,
    messages: Vec<MessageDto>,
    /// Zustell-/Animationszustand optimistisch gesendeter Nachrichten, gekeyt auf
    /// die aktuelle `MessageId` (temporär = `client_msg_id`, nach `Ack` die echte).
    /// Fehlt ein Eintrag, ist die Nachricht voll bestätigt (Opacity 1.0).
    pending: HashMap<MessageId, PendingMsg>,
    /// Geshapte Rich-Text-Layouts, gekeyt auf die `MessageId` (session-weiter Memo —
    /// Channel-Wechsel und neue Nachrichten shapen nur, was wirklich neu/geändert ist).
    msg_layouts: HashMap<MessageId, CachedLayout>,
    /// Läuft gerade ein Scroll-up-Nachladen älterer Nachrichten? (Verhindert Dopplung.)
    older_loading: bool,
    /// Server-Verlauf des aktuellen Channels erschöpft? (Kein weiteres Nachladen.)
    older_exhausted: bool,
    /// Nach einem Prepend (Scroll-up) die Ansicht stabil halten: (vorher oberste
    /// Nachricht, Scroll-Offset davor) — wird nach dem Re-Layout angewandt.
    prepend_anchor: Option<(MessageId, f32)>,
    /// Syntax-Highlighter für Code-Blöcke (einmalig geladen).
    highlighter: Highlighter,
    /// „Kopiert"-Rückmeldung am Copy-Button: (Nachricht, Block-Index, Restsekunden).
    copy_feedback: Option<(MessageId, usize, f32)>,
    composer: Composer,
    layout: Layout,
    dirty: bool,
    scroll: f32,
    stick_bottom: bool,
    /// Sichtbarkeit der Auto-hide-Scrollbar (0 = aus, 1 = voll).
    sb_alpha: f32,
    /// Aktiver Scrollbar-Drag: Greif-Offset der Maus innerhalb des Thumbs.
    sb_drag: Option<f32>,
    /// Per Drag verstellbare Breite der Channel-Sidebar (logische px).
    sidebar_w: f32,
    /// Auf-/Zuklapp-Zustand der beiden Sidebar-Gruppen (in `prefs.json` gemerkt).
    channels_collapsed: bool,
    dms_collapsed: bool,

    // Channel-Verwaltung (Overlays)
    overlay: Overlay,
    new_chan_name: TextField,
    new_chan_topic: TextField,
    new_chan_private: bool,
    members: Vec<ChannelMemberDto>,
    users: Vec<UserDto>,
    browse: Vec<ChannelDto>,
    overlay_status: String,
    overlay_error: bool,

    // Erscheinungsbild
    /// Gewähltes Erscheinungsbild (Schema/Modus/Typografie) — persistiert.
    appearance: Appearance,
    /// Aktiver Tab im Einstellungen-Dialog.
    settings_tab: SettingsTab,
    /// Wurde das Erscheinungsbild bereits in den Renderer übertragen? (Einmalig
    /// im ersten Frame, da der Renderer dort erstmals verfügbar ist.)
    appearance_applied: bool,

    // --- Sprach-/Video-Anrufe ---
    /// Media-Engine (LiveKit) — Audio-Transport + Empfang von Video-Frames.
    media: MediaEngine,
    /// Geteilter Frame-Puffer der Media-Engine (Video-Kacheln lesen hier).
    media_frames: VideoFrameBuffer,
    /// Eigener aktiver Call.
    active_call: Option<ActiveCall>,
    /// Eingehender, klingelnder DM-Anruf.
    incoming_call: Option<IncomingCall>,
    /// Zeit-Akkumulator für Puls-/Klingel-/Timeout-Timing (Sekunden).
    call_anim_t: f32,
    /// Instanzweite Presence: User, die gerade in irgendeinem Call sind ("busy").
    busy_users: HashSet<UserId>,
    /// Pro Channel/DM mit laufendem Call: Teilnehmerzahl (Banner + Sidebar-Icon).
    channel_calls: HashMap<ChannelId, u32>,
    /// Aufgelöster DM-Partner je DM-Channel (für busy-Anzeige & „nicht anrufbar").
    dm_partner: HashMap<ChannelId, UserId>,

    fps_ema: f32,
}

impl DesktopApp {
    fn new() -> Self {
        let known_servers = load_servers();
        let initial_url = known_servers
            .first()
            .map(|s| s.url.clone())
            .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
        // Gemerkte Ansichtspräferenzen: Sidebar-Breite (auf gültigen Bereich
        // geklemmt) und Auf-/Zuklapp-Zustand der Sidebar-Gruppen.
        let prefs = load_prefs();
        let sidebar_w = clamp_sidebar(prefs.sidebar_width.unwrap_or(SIDEBAR_DEFAULT));
        let channels_collapsed = prefs.channels_collapsed.unwrap_or(false);
        let dms_collapsed = prefs.dms_collapsed.unwrap_or(false);
        // Erscheinungsbild aus den Prefs rekonstruieren (Defaults: Midnight/Dunkel/System-Schrift).
        let appearance = Appearance {
            scheme: prefs
                .color_scheme
                .as_deref()
                .and_then(Scheme::from_key)
                .unwrap_or(Scheme::Midnight),
            mode: prefs
                .color_mode
                .as_deref()
                .and_then(Mode::from_key)
                .unwrap_or(Mode::Dark),
            typo: Typography {
                family: prefs
                    .font_family
                    .as_deref()
                    .and_then(FontChoice::from_key)
                    .unwrap_or(FontChoice::System),
                base: prefs.font_base_size.unwrap_or(15.0).clamp(11.0, 24.0),
            },
        };
        let media = MediaEngine::new();
        let media_frames = media.frames();
        let mut app = Self {
            core: ClientCore::new(),
            ui_state: UiState::default(),
            screen: Screen::Server,
            url: TextField::with_text(initial_url),
            known_servers,
            base_url: String::new(),
            server_name: None,
            setup_name: TextField::new(),
            setup_email: TextField::new(),
            setup_user: TextField::new(),
            setup_pass: TextField::new(),
            setup_registration_open: true,
            user: TextField::new(),
            pass: TextField::new(),
            status: "Mit einem modo-Server verbinden".to_string(),
            is_error: false,
            focus_first: true,
            my_id: None,
            channels: Vec::new(),
            current: None,
            messages: Vec::new(),
            pending: HashMap::new(),
            msg_layouts: HashMap::new(),
            older_loading: false,
            older_exhausted: false,
            prepend_anchor: None,
            highlighter: Highlighter::new(),
            copy_feedback: None,
            composer: Composer::new(),
            layout: Layout {
                width: -1.0,
                offsets: Vec::new(),
                rows: Vec::new(),
            },
            dirty: true,
            scroll: 0.0,
            stick_bottom: true,
            sb_alpha: 0.0,
            sb_drag: None,
            sidebar_w,
            channels_collapsed,
            dms_collapsed,
            overlay: Overlay::None,
            new_chan_name: TextField::new(),
            new_chan_topic: TextField::new(),
            new_chan_private: false,
            members: Vec::new(),
            users: Vec::new(),
            browse: Vec::new(),
            overlay_status: String::new(),
            overlay_error: false,
            appearance,
            settings_tab: SettingsTab::Appearance,
            appearance_applied: false,
            media,
            media_frames,
            active_call: None,
            incoming_call: None,
            call_anim_t: 0.0,
            busy_users: HashSet::new(),
            channel_calls: HashMap::new(),
            dm_partner: HashMap::new(),
            fps_ema: 0.0,
        };

        // Gespeicherte Sitzung des zuletzt genutzten Servers? Dann sofort still
        // wiederherstellen, statt den Login-Screen zu zeigen.
        if let Some(entry) = app.known_servers.first().cloned() {
            if let Some(refresh_token) = load_refresh_token(&entry.url) {
                app.base_url = entry.url.clone();
                app.server_name = entry.name.clone();
                app.screen = Screen::Restoring;
                app.status = "stelle Sitzung wieder her …".to_string();
                // Sidebar (und damit der erste Channel) sofort aus dem Cache, noch
                // bevor die Sitzung über das Netzwerk wiederhergestellt ist.
                app.core.hydrate_from_cache(entry.url.clone());
                app.core.dispatch(Command::RestoreSession {
                    base_url: entry.url,
                    refresh_token,
                });
            }
        }
        app
    }

    /// Wechselt den Screen und fokussiert dessen erstes Feld im nächsten Frame.
    fn go_to(&mut self, screen: Screen) {
        self.screen = screen;
        self.focus_first = true;
    }

    /// Tab/Shift+Tab-Navigation über die übergebenen Feld-IDs.
    fn tab_nav(&mut self, input: &FrameInput, fields: &[u64]) {
        for kp in &input.keys {
            if kp.key == Key::Tab {
                let cur = self.ui_state.focused();
                let idx = fields.iter().position(|&i| Some(i) == cur).unwrap_or(0);
                let next = if kp.shift {
                    (idx + fields.len() - 1) % fields.len()
                } else {
                    (idx + 1) % fields.len()
                };
                self.ui_state.focus(fields[next]);
            }
        }
    }

    /// Startet die Server-Status-Abfrage (entscheidet Setup vs. Login).
    fn start_probe(&mut self, base: String) {
        if base.is_empty() {
            self.status = "Bitte eine Server-URL eingeben".to_string();
            self.is_error = true;
            return;
        }
        self.status = "prüfe Server …".to_string();
        self.is_error = false;
        self.core.dispatch(Command::ProbeServer { base_url: base });
    }

    fn open_channel(&mut self, id: ChannelId) {
        self.current = Some(id);
        self.messages.clear();
        self.pending.clear();
        self.dirty = true;
        self.stick_bottom = true;
        // Scroll-up-Zustand des vorigen Channels verwerfen.
        self.older_loading = false;
        self.older_exhausted = false;
        self.prepend_anchor = None;
        // Sofort aus dem lokalen Cache rendern (direkt am Cache-Thread, am
        // Netzwerk-Thread vorbei) …
        self.core.load_channel_from_cache(id);
        // … als zuletzt offenen Channel merken (Wiederherstellung beim nächsten Start) …
        self.core.set_last_channel(id);
        // … und parallel den Server-Verlauf nachziehen (aktualisiert den Cache).
        self.core.dispatch(Command::OpenChannel(id));
    }

    /// Schreibt den vollständigen Ansichts-Zustand nach `prefs.json`. Bewusst
    /// komplett (nicht feldweise), damit kein Aufrufer die übrigen Werte nullt.
    fn persist_prefs(&self) {
        save_prefs(&UiPrefs {
            sidebar_width: Some(self.sidebar_w),
            channels_collapsed: Some(self.channels_collapsed),
            dms_collapsed: Some(self.dms_collapsed),
            color_scheme: Some(self.appearance.scheme.as_str().to_string()),
            color_mode: Some(self.appearance.mode.as_str().to_string()),
            font_family: Some(self.appearance.typo.family.as_str().to_string()),
            font_base_size: Some(self.appearance.typo.base),
        });
    }

    /// Überträgt das gewählte Erscheinungsbild in den Renderer (Tokens, Schrift,
    /// Syntax-Theme) und invalidiert die geshapten Nachrichten-Layouts, damit sie
    /// mit neuen Farben/Größen/Familie neu aufgebaut werden.
    fn apply_appearance(&mut self, r: &mut dyn Renderer) {
        let eff = resolve_mode(self.appearance.mode, r);
        let tokens = build_tokens(self.appearance.scheme, eff);
        r.set_appearance(tokens, self.appearance.typo);
        r.set_font(self.appearance.typo.family);
        self.highlighter.set_dark(eff == EffectiveMode::Dark);
        self.msg_layouts.clear();
        self.dirty = true;
    }

    /// Öffnet den Einstellungen-Dialog (zuletzt gewählter Tab bleibt erhalten).
    fn open_settings(&mut self) {
        self.overlay = Overlay::Settings;
        self.overlay_status.clear();
        self.overlay_error = false;
    }

    /// Öffnet das „Channel hinzufügen"-Overlay im gewünschten Tab.
    fn open_add(&mut self, tab: Overlay) {
        self.overlay = tab;
        self.overlay_status.clear();
        self.overlay_error = false;
        if tab == Overlay::Create {
            self.new_chan_name = TextField::new();
            self.new_chan_topic = TextField::new();
            self.new_chan_private = false;
            self.ui_state.focus(7010);
        } else if tab == Overlay::Browse {
            self.browse.clear();
            self.core.dispatch(Command::LoadBrowse);
        }
    }

    /// Öffnet das Mitglieder-Overlay für den aktiven Channel.
    fn open_members(&mut self) {
        let Some(cid) = self.current else { return };
        self.overlay = Overlay::Members;
        self.overlay_status.clear();
        self.overlay_error = false;
        self.members.clear();
        self.users.clear();
        self.core.dispatch(Command::LoadMembers(cid));
        self.core.dispatch(Command::LoadUsers);
    }

    fn close_overlay(&mut self) {
        self.overlay = Overlay::None;
        self.overlay_status.clear();
        self.overlay_error = false;
    }

    fn apply_events(&mut self) {
        for ev in self.core.poll_events() {
            match ev {
                CoreEvent::Connecting => {
                    self.status = "verbinde …".to_string();
                    self.is_error = false;
                }
                CoreEvent::ServerProbed {
                    base_url,
                    server_name,
                    setup_complete,
                    registration_open,
                } => {
                    self.base_url = base_url.clone();
                    self.server_name = server_name.clone();
                    upsert_server(&base_url, server_name);
                    if setup_complete {
                        self.status = "Bitte anmelden".to_string();
                        self.is_error = false;
                        self.go_to(Screen::Login);
                    } else {
                        self.setup_registration_open = registration_open;
                        self.status =
                            "Server noch nicht eingerichtet — Admin-Konto anlegen".to_string();
                        self.is_error = false;
                        self.go_to(Screen::Setup);
                    }
                }
                CoreEvent::ProbeFailed { error } => {
                    self.status = error;
                    self.is_error = true;
                    // bleibt auf dem Server-Screen
                }
                CoreEvent::Connected { user } => {
                    self.my_id = Some(user.id);
                    self.status = format!("verbunden als @{}", user.username);
                    self.is_error = false;
                    self.screen = Screen::Chat;
                    // Server merken — Name aus Probe oder frisch im Setup eingegeben.
                    let name = self.server_name.clone().or_else(|| {
                        let n = self.setup_name.text().trim();
                        (!n.is_empty()).then(|| n.to_string())
                    });
                    if !self.base_url.is_empty() {
                        upsert_server(&self.base_url, name);
                    }
                    self.core.dispatch(Command::LoadChannels);
                    // Nach einem Reconnect den aktiven Channel neu abonnieren.
                    if let Some(cid) = self.current {
                        self.core.dispatch(Command::OpenChannel(cid));
                    }
                }
                CoreEvent::ConnectFailed { error } => {
                    self.status = error;
                    self.is_error = true;
                    if self.screen == Screen::Restoring {
                        // Wiederherstellung transient gescheitert (z. B. Server offline) —
                        // Token behalten, zurück zur Server-Auswahl für einen neuen Versuch.
                        self.go_to(Screen::Server);
                    }
                    // Sonst bleibt der Screen (Login oder Setup) — kein erzwungener Wechsel.
                }
                CoreEvent::SessionPersist {
                    base_url,
                    refresh_token,
                } => {
                    save_refresh_token(&base_url, &refresh_token);
                }
                CoreEvent::SessionInvalid { base_url } => {
                    // Refresh-Token endgültig ungültig → verwerfen und neu anmelden lassen.
                    clear_refresh_token(&base_url);
                    self.go_to(Screen::Login);
                    self.status = "Sitzung abgelaufen — bitte erneut anmelden".to_string();
                    self.is_error = true;
                }
                CoreEvent::Disconnected => {
                    self.status = "Verbindung getrennt".to_string();
                    self.is_error = true;
                }
                CoreEvent::Hydrated {
                    channels,
                    last_channel,
                } => {
                    // Startup aus dem Cache: Sidebar setzen und den **zuletzt** offenen
                    // Channel wiederherstellen (Fallback: erster), aber nur solange noch
                    // nichts ausgewählt ist — kein blindes Springen auf den ersten.
                    self.channels = channels;
                    if self.current.is_none() {
                        let target = last_channel
                            .filter(|id| self.channels.iter().any(|c| c.id == *id))
                            .or_else(|| self.channels.first().map(|c| c.id));
                        if let Some(id) = target {
                            self.open_channel(id);
                        }
                    }
                }
                CoreEvent::Channels(list) => {
                    self.channels = list;
                    // Aktiven Channel verloren (z. B. nach Verlassen)? Auf den ersten wechseln.
                    let still_member = self
                        .current
                        .is_some_and(|cur| self.channels.iter().any(|c| c.id == cur));
                    if !still_member {
                        self.current = None;
                        if let Some(first) = self.channels.first().map(|c| c.id) {
                            self.open_channel(first);
                        }
                    }
                }
                CoreEvent::ChannelCreated(channel) => {
                    let id = channel.id;
                    if !self.channels.iter().any(|c| c.id == id) {
                        self.channels.push(channel);
                    }
                    self.core.dispatch(Command::LoadChannels);
                    self.close_overlay();
                    self.open_channel(id);
                    self.ui_state.focus(COMPOSER_ID);
                }
                CoreEvent::JoinedChannel(id) => {
                    self.core.dispatch(Command::LoadChannels);
                    self.close_overlay();
                    self.open_channel(id);
                    self.ui_state.focus(COMPOSER_ID);
                }
                CoreEvent::BrowseChannels(list) => {
                    self.browse = list;
                }
                CoreEvent::Members {
                    channel_id,
                    members,
                } => {
                    // DM-Partner merken (für busy-Anzeige & „nicht anrufbar").
                    let is_dm = self
                        .channels
                        .iter()
                        .any(|c| c.id == channel_id && c.kind == ChannelKind::Dm);
                    if is_dm {
                        if let Some(partner) =
                            members.iter().map(|m| m.user.id).find(|id| Some(*id) != self.my_id)
                        {
                            self.dm_partner.insert(channel_id, partner);
                        }
                    }
                    if self.current == Some(channel_id) {
                        self.members = members;
                    }
                }
                CoreEvent::Users(list) => {
                    self.users = list;
                }
                CoreEvent::ChannelMessages {
                    channel_id,
                    messages,
                    ..
                } => {
                    if self.current == Some(channel_id) {
                        self.messages = messages;
                        self.dirty = true;
                        self.stick_bottom = true;
                    }
                }
                CoreEvent::OlderMessages {
                    channel_id,
                    messages,
                    has_more,
                } => {
                    if self.current == Some(channel_id) {
                        self.older_loading = false;
                        if !has_more {
                            self.older_exhausted = true;
                        }
                        // Nur tatsächlich neue (noch nicht geladene) Nachrichten voranstellen.
                        let known: HashSet<MessageId> =
                            self.messages.iter().map(|m| m.id).collect();
                        let mut older: Vec<MessageDto> = messages
                            .into_iter()
                            .filter(|m| !known.contains(&m.id))
                            .collect();
                        if !older.is_empty() {
                            // Anker = bisher oberste Nachricht, um die Ansicht nach dem
                            // Voranstellen an derselben Stelle zu halten (kein Sprung).
                            if let Some(first) = self.messages.first().map(|m| m.id) {
                                self.prepend_anchor = Some((first, self.scroll));
                            }
                            older.extend(std::mem::take(&mut self.messages));
                            self.messages = older;
                            self.dirty = true;
                        }
                    }
                }
                CoreEvent::MessageCreated(m) => {
                    if self.current == Some(m.channel_id) {
                        if let Some(idx) = self.messages.iter().position(|x| x.id == m.id) {
                            // Bereits vorhanden (eigene, via `Ack` reconciliierte Nachricht):
                            // autoritatives DTO übernehmen, laufende Animation behalten.
                            self.messages[idx] = m;
                            self.dirty = true;
                        } else if Some(m.author_id) == self.my_id
                            && self.reconcile_optimistic(&m)
                        {
                            // Reorder-Fallback: MessageCreated traf vor dem Ack ein.
                            self.dirty = true;
                            self.stick_bottom = true;
                        } else {
                            self.messages.push(m);
                            self.dirty = true;
                            self.stick_bottom = true;
                        }
                    }
                }
                CoreEvent::MessageAck {
                    client_msg_id,
                    message_id,
                    ..
                } => {
                    let temp = MessageId::from(client_msg_id);
                    if let Some(msg) = self.messages.iter_mut().find(|x| x.id == temp) {
                        msg.id = message_id;
                    }
                    if let Some(mut p) = self.pending.remove(&temp) {
                        p.confirm();
                        self.pending.insert(message_id, p);
                    }
                }
                CoreEvent::MessageFailed {
                    client_msg_id,
                    error,
                } => {
                    let temp = MessageId::from(client_msg_id);
                    if let Some(p) = self.pending.get_mut(&temp) {
                        p.fail();
                    }
                    self.status = error;
                    self.is_error = true;
                }
                CoreEvent::MessageUpdated {
                    message_id,
                    channel_id,
                    body,
                    edited_at,
                } => {
                    if self.current == Some(channel_id) {
                        if let Some(msg) = self.messages.iter_mut().find(|x| x.id == message_id) {
                            msg.body = body;
                            msg.edited_at = Some(edited_at);
                            self.dirty = true;
                        }
                    }
                }
                CoreEvent::MessageDeleted {
                    message_id,
                    channel_id,
                } => {
                    if self.current == Some(channel_id) {
                        self.messages.retain(|x| x.id != message_id);
                        self.dirty = true;
                    }
                }
                CoreEvent::PresenceChanged { user_id, in_call } => {
                    if in_call {
                        self.busy_users.insert(user_id);
                    } else {
                        self.busy_users.remove(&user_id);
                    }
                }
                CoreEvent::ChannelCallState {
                    channel_id,
                    active,
                    participant_count,
                } => {
                    if active {
                        self.channel_calls.insert(channel_id, participant_count);
                    } else {
                        self.channel_calls.remove(&channel_id);
                        // Lief hier mein eigener Call? Dann wurde er entfernt beendet.
                        if self.active_call.as_ref().map(|c| c.channel_id) == Some(channel_id) {
                            self.hangup_local();
                        }
                        // Klingelte es für diesen Channel? Anruf wurde abgebrochen.
                        if self.incoming_call.as_ref().map(|c| c.channel_id) == Some(channel_id) {
                            self.incoming_call = None;
                        }
                    }
                }
                CoreEvent::IncomingCall {
                    channel_id,
                    from_user_id,
                    video,
                } => {
                    // Nicht klingeln, wenn ich bereits in einem Call bin.
                    if self.active_call.is_none() {
                        let from_name = self.user_label(from_user_id);
                        self.incoming_call = Some(IncomingCall {
                            channel_id,
                            from_name,
                            video,
                            since: self.call_anim_t,
                        });
                    }
                }
                CoreEvent::CallTokenReady {
                    channel_id,
                    livekit_url,
                    token,
                    video,
                } => {
                    self.incoming_call = None;
                    self.media.send(MediaCommand::Connect {
                        url: livekit_url,
                        token,
                        video,
                    });
                    self.active_call = Some(ActiveCall {
                        channel_id,
                        mic_enabled: true,
                        camera_enabled: video,
                        participants: Vec::new(),
                    });
                }
                CoreEvent::CallTokenFailed { channel_id, error } => {
                    self.status = error;
                    self.is_error = true;
                    if self.incoming_call.as_ref().map(|c| c.channel_id) == Some(channel_id) {
                        self.incoming_call = None;
                    }
                }
                CoreEvent::Error(e) => {
                    self.status = e;
                    self.is_error = true;
                }
            }
        }
    }

    /// Liest die Media-Engine-Events (Teilnehmer, Verbindungsstatus) und spiegelt
    /// sie in den aktiven Call.
    fn apply_media_events(&mut self) {
        for ev in self.media.poll_events() {
            match ev {
                MediaEvent::Participants(list) => {
                    if let Some(call) = self.active_call.as_mut() {
                        call.participants = list;
                    }
                }
                MediaEvent::Disconnected | MediaEvent::Failed(_) => {
                    self.active_call = None;
                }
                MediaEvent::Connected => {}
            }
        }
    }

    /// Anzeigename eines Nutzers (aus der geladenen Nutzerliste, sonst gekürzte ID).
    fn user_label(&self, user_id: UserId) -> String {
        if let Some(u) = self.users.iter().find(|u| u.id == user_id) {
            u.display_name.clone().unwrap_or_else(|| u.username.clone())
        } else {
            user_id.to_string()[..8].to_string()
        }
    }

    /// Beendet den eigenen Call **lokal** (Media trennen, Zustand löschen) — ohne
    /// erneutes Signal an den Server (z. B. wenn der Server den Call beendet hat).
    fn hangup_local(&mut self) {
        self.media.send(MediaCommand::Disconnect);
        self.active_call = None;
    }

    /// Startet/betritt einen Call im aktuellen Channel bzw. einer DM (Token-Anfrage).
    fn start_call(&mut self, channel_id: ChannelId, video: bool) {
        if self.active_call.is_some() {
            return;
        }
        // „Nicht anrufbar": DM-Partner ist bereits in einem Gespräch (der Server
        // lehnt es ohnehin ab — hier nur die sofortige UI-Rückmeldung).
        if let Some(partner) = self.dm_partner.get(&channel_id) {
            if self.busy_users.contains(partner) {
                self.status = "Teilnehmer ist gerade in einem Gespräch".to_string();
                self.is_error = true;
                return;
            }
        }
        self.core.dispatch(Command::StartCall { channel_id, video });
    }

    /// Verlässt den aktiven Call (Media trennen + Server-Signal).
    fn hangup(&mut self) {
        if let Some(call) = self.active_call.take() {
            self.media.send(MediaCommand::Disconnect);
            self.core.dispatch(Command::LeaveCall {
                channel_id: call.channel_id,
            });
        }
    }

    fn author_label(&self, m: &MessageDto) -> String {
        if Some(m.author_id) == self.my_id {
            "ich".to_string()
        } else if let Some(name) = &m.author_name {
            format!("@{name}")
        } else {
            format!("@{}", &m.author_id.to_string()[..8])
        }
    }

    /// Reorder-Fallback: ordnet ein eingehendes `MessageCreated` einer noch
    /// unbestätigten optimistischen Nachricht (gleicher Body) zu, falls das `Ack`
    /// noch nicht eingetroffen ist. Liefert `true`, wenn zugeordnet wurde.
    fn reconcile_optimistic(&mut self, m: &MessageDto) -> bool {
        let temp = self.messages.iter().find_map(|x| {
            let p = self.pending.get(&x.id)?;
            (x.body == m.body && matches!(p.phase, SendPhase::FadeIn | SendPhase::Waiting))
                .then_some(x.id)
        });
        let Some(temp) = temp else { return false };
        if let Some(msg) = self.messages.iter_mut().find(|x| x.id == temp) {
            *msg = m.clone();
        }
        if let Some(mut p) = self.pending.remove(&temp) {
            p.confirm();
            self.pending.insert(m.id, p);
        }
        true
    }

    /// Baut bei Bedarf (Inhalt/Breite geändert) die Rich-Text-Layouts aller
    /// Nachrichten neu und berechnet die Scroll-Offsets.
    fn ensure_layout(&mut self, r: &mut dyn Renderer, wrap_w: f32) {
        let width_changed = (self.layout.width - wrap_w).abs() >= 0.5;
        if !self.dirty && !width_changed {
            return;
        }
        // Bei neuer Umbruchbreite sind alle Shapes ungültig; ansonsten den Memo
        // behalten (nur wirklich neue/geänderte Nachrichten werden geshapt). Eine
        // harte Obergrenze verhindert unbegrenztes Wachstum über die Session.
        if width_changed || self.msg_layouts.len() > MAX_CACHED_LAYOUTS {
            self.msg_layouts.clear();
        }
        let tk = *r.tokens();
        let typo = *r.typography();
        let author_h = r.line_height(typo.body());
        let theme = MsgTheme {
            font_size: typo.body(),
            text: tk.text,
            muted: tk.text_muted,
            link: tk.link,
            code_text: tk.code_text,
            code_bg: tk.code_bg,
            code_border: tk.code_border,
            inline_code_bg: tk.inline_code_bg,
            quote_bar: tk.quote_bar,
            divider: tk.divider,
        };
        let now = now_millis();
        let mut offsets = Vec::with_capacity(self.messages.len() + 1);
        let mut rows = Vec::with_capacity(self.messages.len());
        let mut y = LIST_TOP_PAD;
        let mut prev: Option<&MessageDto> = None;
        for m in &self.messages {
            // Gruppen-/Tagesgrenze: neuer Tag → Separator + neue Gruppe; sonst
            // gruppieren, solange derselbe Autor innerhalb des Zeitfensters schreibt.
            let new_day = prev.is_none_or(|p| !same_local_day(p.created_at, m.created_at));
            let (group_start, day_label_opt) = if new_day {
                y += DAY_SEP_TOP_GAP + DAY_SEP_H + DAY_SEP_BELOW;
                (true, Some(day_label(m.created_at, now)))
            } else {
                let same_author = prev.map(|p| p.author_id) == Some(m.author_id);
                let close = prev.is_some_and(|p| m.created_at - p.created_at <= GROUP_WINDOW_MS);
                let group_start = !(same_author && close);
                y += if group_start { GROUP_GAP } else { STACK_GAP };
                (group_start, None)
            };
            offsets.push(y);

            let bh = body_hash(&m.body);
            // Treffer im Memo (gleiche ID, unveränderter Body)? Dann nur die Höhe lesen.
            let cached_h = match self.msg_layouts.get(&m.id) {
                Some(c) if c.body_hash == bh => Some(c.ml.height),
                _ => None,
            };
            let height = match cached_h {
                Some(h) => h,
                None => {
                    let doc = modo_markup::parse(&m.body);
                    let ml = build_message(&doc, wrap_w, &theme, &self.highlighter, r);
                    let h = ml.height;
                    self.msg_layouts.insert(m.id, CachedLayout { ml, body_hash: bh });
                    h
                }
            };
            let header_h = if group_start { author_h + HEADER_GAP } else { 0.0 };
            y += header_h + height;
            rows.push(RowMeta {
                group_start,
                day_label: day_label_opt,
            });
            prev = Some(m);
        }
        offsets.push(y + LIST_BOTTOM_PAD);
        self.layout = Layout {
            width: wrap_w,
            offsets,
            rows,
        };
        self.dirty = false;
    }

    fn server_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let tk = *r.tokens();
        let typo = *r.typography();
        r.clear(tk.bg_app);

        let fx = ((vw - FORM_W) * 0.5).max(20.0);
        let mut y = (vh * 0.5 - 170.0).max(40.0);

        r.draw_text("modo", (fx, y), typo.h_screen(), tk.text, None);
        y += 44.0;
        r.draw_text(
            "Mit welchem Server möchtest du dich verbinden?",
            (fx, y),
            typo.small(),
            tk.text_muted,
            None,
        );
        y += 30.0;

        let mut pick: Option<String> = None;
        let go = {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.label((fx, y), "Server-URL", tk.text_muted);
            let s_url = ui.text_input(
                1,
                Rect::new(fx, y + 20.0, FORM_W, 34.0),
                &mut self.url,
                "https://chat.example.com",
            );
            let btn = ui.button(2, Rect::new(fx, y + 64.0, FORM_W, 38.0), "Weiter");

            if !self.known_servers.is_empty() {
                ui.label((fx, y + 140.0), "Zuletzt genutzt", tk.text_muted);
                for (idx, s) in self.known_servers.iter().enumerate().take(5) {
                    let label = match &s.name {
                        Some(n) => format!("{n}  ·  {}", s.url),
                        None => s.url.clone(),
                    };
                    let rect = Rect::new(fx, y + 162.0 + idx as f32 * 32.0, FORM_W, 30.0);
                    if ui.list_item(100 + idx as u64, rect, &label, false) {
                        pick = Some(s.url.clone());
                    }
                }
            }
            btn || s_url
        };

        if self.focus_first {
            self.ui_state.focus(1);
            self.focus_first = false;
        }
        // URL-Feld + „Weiter"-Button per Tab erreichbar.
        self.tab_nav(input, &[1, 2]);

        let color = if self.is_error { tk.text_error } else { tk.text_muted };
        r.draw_text(&self.status, (fx, y + 112.0), typo.small(), color, None);

        if let Some(u) = pick {
            self.url = TextField::with_text(u.clone());
            self.start_probe(u.trim().to_string());
        } else if go {
            let base = self.url.text().trim().to_string();
            self.start_probe(base);
        }
    }

    fn setup_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let tk = *r.tokens();
        let typo = *r.typography();
        r.clear(tk.bg_app);

        let fx = ((vw - FORM_W) * 0.5).max(20.0);
        let mut y = (vh * 0.5 - 230.0).max(24.0);

        r.draw_text("Server einrichten", (fx, y), typo.h_setup(), tk.text, None);
        y += 34.0;
        r.draw_text(
            &format!("Admin-Konto für {}", self.base_url),
            (fx, y),
            typo.tiny(),
            tk.text_muted,
            None,
        );
        y += 28.0;

        let (submit, back) = {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.label((fx, y), "Server-Name", tk.text_muted);
            let s1 = ui.text_input(
                10,
                Rect::new(fx, y + 20.0, FORM_W, 32.0),
                &mut self.setup_name,
                "Mein Team",
            );
            ui.label((fx, y + 58.0), "Admin-Email", tk.text_muted);
            let s2 = ui.text_input(
                11,
                Rect::new(fx, y + 78.0, FORM_W, 32.0),
                &mut self.setup_email,
                "admin@example.com",
            );
            ui.label((fx, y + 116.0), "Admin-Benutzername", tk.text_muted);
            let s3 = ui.text_input(
                12,
                Rect::new(fx, y + 136.0, FORM_W, 32.0),
                &mut self.setup_user,
                "admin",
            );
            ui.label((fx, y + 174.0), "Admin-Passwort", tk.text_muted);
            let s4 = ui.password_input(
                13,
                Rect::new(fx, y + 194.0, FORM_W, 32.0),
                &mut self.setup_pass,
                "",
            );
            if ui.checkbox(
                14,
                Rect::new(fx, y + 236.0, FORM_W, 26.0),
                "Offene Registrierung erlauben",
                self.setup_registration_open,
            ) {
                self.setup_registration_open = !self.setup_registration_open;
            }
            let btn = ui.button(15, Rect::new(fx, y + 274.0, FORM_W, 38.0), "Server einrichten");
            let back = ui.button(16, Rect::new(fx, y + 320.0, FORM_W, 28.0), "Anderer Server");
            (btn || s1 || s2 || s3 || s4, back)
        };

        if self.focus_first {
            self.ui_state.focus(10);
            self.focus_first = false;
        }
        // Felder + Checkbox (14) + beide Buttons (15, 16) per Tab erreichbar.
        self.tab_nav(input, &[10, 11, 12, 13, 14, 15, 16]);

        let color = if self.is_error { tk.text_error } else { tk.text_muted };
        r.draw_text(&self.status, (fx, y + 358.0), typo.small(), color, None);

        if back {
            self.go_to(Screen::Server);
        } else if submit {
            let server_name = self.setup_name.text().trim().to_string();
            let email = self.setup_email.text().trim().to_string();
            let username = self.setup_user.text().trim().to_string();
            let password = self.setup_pass.text().to_string();
            if server_name.is_empty() || email.is_empty() || username.is_empty() || password.is_empty()
            {
                self.status = "Bitte alle Felder ausfüllen".to_string();
                self.is_error = true;
            } else {
                self.status = "richte ein …".to_string();
                self.is_error = false;
                self.core.dispatch(Command::SetupServer {
                    base_url: self.base_url.clone(),
                    server_name,
                    email,
                    username,
                    password,
                    display_name: None,
                    registration_open: self.setup_registration_open,
                });
            }
        }
    }

    fn login_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let tk = *r.tokens();
        let typo = *r.typography();
        r.clear(tk.bg_app);

        let fx = ((vw - FORM_W) * 0.5).max(20.0);
        let mut y = (vh * 0.5 - 150.0).max(40.0);

        let title = self
            .server_name
            .clone()
            .unwrap_or_else(|| self.base_url.clone());
        r.draw_text(&title, (fx, y), typo.h_login(), tk.text, None);
        y += 30.0;
        r.draw_text(&self.base_url, (fx, y), typo.tiny(), tk.text_muted, None);
        y += 30.0;

        let (go, back) = {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.label((fx, y), "Benutzername oder Email", tk.text_muted);
            let s_user = ui.text_input(
                20,
                Rect::new(fx, y + 20.0, FORM_W, 34.0),
                &mut self.user,
                "anna",
            );
            ui.label((fx, y + 64.0), "Passwort", tk.text_muted);
            let s_pw =
                ui.password_input(21, Rect::new(fx, y + 84.0, FORM_W, 34.0), &mut self.pass, "");
            let btn = ui.button(22, Rect::new(fx, y + 132.0, FORM_W, 38.0), "Anmelden");
            let back = ui.button(23, Rect::new(fx, y + 178.0, FORM_W, 28.0), "Anderer Server");
            (btn || s_user || s_pw, back)
        };

        if self.focus_first {
            self.ui_state.focus(20);
            self.focus_first = false;
        }
        // Felder + beide Buttons (Anmelden, Anderer Server) per Tab erreichbar.
        self.tab_nav(input, &[20, 21, 22, 23]);

        let color = if self.is_error { tk.text_error } else { tk.text_muted };
        r.draw_text(&self.status, (fx, y + 218.0), typo.small(), color, None);

        if back {
            self.go_to(Screen::Server);
        } else if go {
            let login = self.user.text().trim().to_string();
            let password = self.pass.text().to_string();
            if login.is_empty() || password.is_empty() {
                self.status = "Bitte Benutzer und Passwort ausfüllen".to_string();
                self.is_error = true;
            } else {
                self.status = "verbinde …".to_string();
                self.is_error = false;
                self.core.dispatch(Command::Connect {
                    base_url: self.base_url.clone(),
                    login,
                    password,
                });
            }
        }
    }

    fn restoring_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let tk = *r.tokens();
        let typo = *r.typography();
        r.clear(tk.bg_app);

        let fx = ((vw - FORM_W) * 0.5).max(20.0);
        let y = (vh * 0.5 - 60.0).max(40.0);

        r.draw_text("modo", (fx, y), typo.h_screen(), tk.text, None);
        let title = self
            .server_name
            .clone()
            .unwrap_or_else(|| self.base_url.clone());
        r.draw_text(&title, (fx, y + 44.0), typo.body(), tk.text_muted, None);
        let color = if self.is_error { tk.text_error } else { tk.text_muted };
        r.draw_text(&self.status, (fx, y + 70.0), typo.small(), color, None);
    }

    fn chat_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let tk = *r.tokens();
        let typo = *r.typography();
        let font = typo.body();
        // „Kopiert"-Rückmeldung auslaufen lassen.
        if let Some((_, _, t)) = self.copy_feedback.as_mut() {
            *t -= input.dt;
            if *t <= 0.0 {
                self.copy_feedback = None;
            }
        }
        // Sende-Animationen fortschreiben; voll bestätigte Einträge entfernen.
        if !self.pending.is_empty() {
            self.pending.retain(|_, p| !p.tick(input.dt));
        }
        // Anruf-Timer (Puls, Klingel-Timeout) fortschreiben.
        self.call_anim_t += input.dt;
        if let Some(inc) = &self.incoming_call {
            if self.call_anim_t - inc.since > INCOMING_TIMEOUT_SECS {
                self.incoming_call = None;
            }
        }
        let content_x = RAIL_W + self.sidebar_w;
        let wrap_w = (vw - content_x - PAD_X * 2.0).max(40.0);

        // Composer-Region: Toolbar + mehrzeiliges Eingabefeld, das mit dem Inhalt
        // wächst (bis COMPOSER_MAX_LINES, dann scrollt es intern).
        let comp_rect_w = (vw - content_x - 24.0).max(60.0);
        let comp_inner_w = (comp_rect_w - 20.0).max(20.0);
        let comp_text_h =
            composer_content_height(&self.composer, comp_inner_w, font, COMPOSER_MAX_LINES, r);
        // Composer-Karte (Slack-Stil): Textbereich, dann eine Leerzeile, dann die
        // Senden-Zeile mit dem Button unten rechts → bei leerer Eingabe ~3 Zeilen hoch.
        let line_h = r.line_height(font);
        let composer_bottom_inset = line_h + SEND_ROW_H;
        let card_h = comp_text_h + composer_bottom_inset;
        let composer_region_h = TOOLBAR_H + card_h + 12.0;

        let channel_name = self
            .current
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "—".to_string());

        // --- Chrome (nicht-interaktiv) ---
        r.clear(tk.bg_app);
        r.fill_rect(Rect::new(0.0, 0.0, RAIL_W, vh), tk.bg_rail);
        r.fill_rect(Rect::new(RAIL_W, 0.0, self.sidebar_w, vh), tk.bg_sidebar);
        r.fill_rect(Rect::new(content_x - 1.0, 0.0, 1.0, vh), tk.divider);
        r.fill_rect(Rect::new(content_x, 0.0, vw - content_x, HEADER_H), tk.bg_header);

        // Channel-Pane-Header: Server-Name + Verbindungsstatus (klein).
        let server_title = self
            .server_name
            .clone()
            .unwrap_or_else(|| "modo".to_string());
        r.set_clip(Some(Rect::new(
            RAIL_W,
            0.0,
            (self.sidebar_w - 40.0).max(0.0),
            HEADER_H,
        )));
        r.draw_text(&server_title, (RAIL_W + 12.0, 8.0), font, tk.text, None);
        let status_color = if self.is_error { tk.text_error } else { tk.text_muted };
        r.draw_text(
            &self.status,
            (RAIL_W + 12.0, 27.0),
            typo.micro(),
            status_color,
            None,
        );
        r.set_clip(None);

        // Main-Header: aktueller Channel.
        r.draw_text(
            &format!("# {channel_name}"),
            (content_x + PAD_X, 12.0),
            typo.header(),
            tk.text,
            None,
        );

        // --- Nachrichtenliste (variable Höhen) ---
        self.ensure_layout(r, wrap_w);
        let list_top = HEADER_H;
        // Oberkante der festen Composer-Region (unverändert am unteren Rand).
        let toolbar_top = vh - composer_region_h;
        // „Anruf beitreten"-Banner: nur in einem **Channel** (nicht DM) mit
        // laufendem Call, in dem ich nicht selbst stecke. DM-Calls klingeln und
        // zeigen den Annehmen/Ablehnen-Dialog statt eines Banners.
        let call_banner = self.current.is_some_and(|id| {
            self.channel_calls.contains_key(&id)
                && self.active_call.as_ref().map(|c| c.channel_id) != Some(id)
                && self
                    .channels
                    .iter()
                    .any(|c| c.id == id && c.kind == ChannelKind::Channel)
        });
        let banner_h = if call_banner { CALL_BANNER_H } else { 0.0 };
        // Die Nachrichtenliste rückt um die Bannerhöhe nach oben.
        let list_bottom = toolbar_top - banner_h;
        let list_h = (list_bottom - list_top).max(0.0);
        let total = self.layout.offsets.last().copied().unwrap_or(0.0);
        let max_scroll = (total - list_h).max(0.0);
        // Nach einem Scroll-up-Prepend die Ansicht stabil halten: die vorher oberste
        // Nachricht bleibt an ihrer Bildschirmposition (Scroll um die Höhe der neu
        // vorangestellten Zeilen erhöhen).
        if let Some((anchor_id, prev_scroll)) = self.prepend_anchor.take() {
            if let Some(idx) = self.messages.iter().position(|m| m.id == anchor_id) {
                self.scroll = (prev_scroll + self.layout.offsets[idx]).min(max_scroll);
            }
        }
        if self.stick_bottom {
            self.scroll = max_scroll;
            self.stick_bottom = false;
        }
        // Bei offenem Overlay nicht scrollen (modal).
        if self.overlay == Overlay::None
            && input.mouse.0 >= content_x
            && input.mouse.1 < list_bottom
        {
            self.scroll = (self.scroll - input.scroll_y * 60.0).clamp(0.0, max_scroll);
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        // --- Auto-hide-Scrollbar: Sichtbarkeit + Thumb-Drag ---
        if max_scroll > 0.0 && self.overlay == Overlay::None {
            let thumb_h = (list_h / total * list_h).clamp(SB_MIN_THUMB, list_h);
            let travel = (list_h - thumb_h).max(0.0);
            let thumb_y = list_top + self.scroll / max_scroll * travel;
            let thumb_rect = Rect::new(vw - SB_W - SB_MARGIN, thumb_y, SB_W, thumb_h);
            if input.mouse_pressed && thumb_rect.contains(input.mouse.0, input.mouse.1) {
                self.sb_drag = Some(input.mouse.1 - thumb_y);
            }
            if let Some(grab) = self.sb_drag {
                if input.mouse_down {
                    let want = (input.mouse.1 - grab - list_top) / travel.max(1.0) * max_scroll;
                    self.scroll = want.clamp(0.0, max_scroll);
                } else {
                    self.sb_drag = None;
                }
            }
            // Sichtbar bei Scroll-Aktivität, Maus nahe dem rechten Rand oder beim Drag;
            // sonst über `SB_FADE` ausblenden.
            let near = input.mouse.1 >= list_top
                && input.mouse.1 < list_bottom
                && input.mouse.0 >= vw - 24.0;
            if input.scroll_y != 0.0 || near || self.sb_drag.is_some() {
                self.sb_alpha = 1.0;
            } else {
                self.sb_alpha = (self.sb_alpha - input.dt / SB_FADE).max(0.0);
            }
        } else {
            self.sb_drag = None;
            self.sb_alpha = 0.0;
        }

        // Nahe am oberen Rand eines überlaufenden Verlaufs → ältere Nachrichten vom
        // Server nachladen (einmal pro Seite, via `older_loading` entprellt).
        if max_scroll > 0.0
            && self.scroll <= 4.0
            && !self.older_loading
            && !self.older_exhausted
        {
            if let (Some(cid), Some(oldest)) = (self.current, self.messages.first().map(|m| m.id)) {
                self.older_loading = true;
                self.core.dispatch(Command::LoadOlder {
                    channel_id: cid,
                    before: oldest,
                });
            }
        }

        let n = self.messages.len();
        let first = self
            .layout
            .offsets
            .partition_point(|&o| o <= self.scroll)
            .saturating_sub(1);
        let last = self
            .layout
            .offsets
            .partition_point(|&o| o < self.scroll + list_h)
            .min(n);
        let author_h = r.line_height(font);
        let mut link_hover: Option<String> = None;
        let mut copy_hover = false;
        let mut copy_click: Option<(MessageId, usize, String)> = None;
        // Ein klingelnder Anruf ist ebenfalls modal (blockiert den Chat dahinter).
        let modal = self.overlay != Overlay::None || self.incoming_call.is_some();
        let in_list = |my: f32| my >= list_top && my < list_bottom;
        r.set_clip(Some(Rect::new(content_x, list_top, vw - content_x, list_h)));
        for i in first..last {
            let top = list_top + self.layout.offsets[i] - self.scroll;
            let m = &self.messages[i];
            let mid = m.id;
            let row = &self.layout.rows[i];
            let group_start = row.group_start;
            let ax = content_x + PAD_X;
            let mine = Some(m.author_id) == self.my_id;
            let tiny_dy = (author_h - r.line_height(typo.tiny())) * 0.5;

            // --- Tages-Separator über dieser Nachricht: Hairline + zentrierte Badge ---
            if let Some(date) = &row.day_label {
                let cy = (top - DAY_SEP_BELOW - DAY_SEP_H * 0.5).round();
                let x1 = (vw - PAD_X).max(ax);
                r.fill_rect(Rect::new(ax, cy, (x1 - ax).max(0.0), 1.0), tk.divider);
                let lw = r.measure_text(date, typo.tiny(), None).0;
                let bw = lw + 20.0;
                let bh = DAY_SEP_H - 6.0;
                let bx = (content_x + (vw - content_x - bw) * 0.5).round();
                let by = (cy - bh * 0.5).round();
                // 1px-Rahmen: border-Pill unten, bg_app-Pill 1px eingerückt darüber.
                r.fill_round_rect(Rect::new(bx, by, bw, bh), bh * 0.5, tk.border);
                r.fill_round_rect(
                    Rect::new(bx + 1.0, by + 1.0, bw - 2.0, bh - 2.0),
                    (bh * 0.5 - 1.0).max(0.0),
                    tk.bg_app,
                );
                let ty = (by + (bh - r.line_height(typo.tiny())) * 0.5).round();
                r.draw_text(
                    date,
                    ((bx + (bw - lw) * 0.5).round(), ty),
                    typo.tiny(),
                    tk.text_muted,
                    None,
                );
            }

            // Gecachtes Layout + Body-Höhe (für Hover-Band und Zeichnen).
            let cached = self.msg_layouts.get(&mid);
            let body_h = cached.map(|c| c.ml.height).unwrap_or(0.0);
            let header_h = if group_start { author_h + HEADER_GAP } else { 0.0 };
            let content_h = header_h + body_h;

            // --- Hover-Band (volle Breite, dezent) hinter dem Inhalt ---
            let row_rect = Rect::new(content_x, top - 2.0, (vw - content_x).max(0.0), content_h + 4.0);
            let row_hover =
                !modal && in_list(input.mouse.1) && row_rect.contains(input.mouse.0, input.mouse.1);
            if row_hover {
                r.fill_rect(row_rect, tk.item_hover);
            }

            // Optimistisch gesendete Nachrichten gedimmt zeichnen, bis bestätigt.
            let (opacity, failed) = match self.pending.get(&mid) {
                Some(p) => (p.opacity, p.phase == SendPhase::Failed),
                None => (1.0, false),
            };
            r.set_opacity(opacity);

            // Autorzeile (Name + Uhrzeit) nur am Gruppenkopf — sonst eng gestapelt.
            let mut info_x = ax;
            if group_start {
                let suffix = if m.edited_at.is_some() {
                    "  (bearbeitet)"
                } else {
                    ""
                };
                let head = format!("{}{suffix}", self.author_label(m));
                r.draw_text(
                    &head,
                    (ax, top),
                    font,
                    if mine { tk.text_mine } else { tk.text_author },
                    None,
                );
                let hw = r.measure_text(&head, font, None).0;
                let time = fmt_time(m.created_at);
                let tx = ax + hw + 8.0;
                r.draw_text(&time, (tx, top + tiny_dy), typo.tiny(), tk.text_muted, None);
                info_x = tx + r.measure_text(&time, typo.tiny(), None).0 + 8.0;
            }

            let body_origin = (ax, top + header_h);
            // Welcher Block dieser Nachricht zeigt gerade „Kopiert"?
            let feedback_block = self
                .copy_feedback
                .and_then(|(fid, bi, _)| (fid == mid).then_some(bi));
            if let Some(c) = cached {
                let ml = &c.ml;
                ml.draw(body_origin, r);

                if !modal && input.mouse.0 >= content_x && in_list(input.mouse.1) {
                    if let Some(href) = ml.link_at(body_origin, input.mouse) {
                        link_hover = Some(href.to_string());
                    }
                }

                // Copy-Buttons der Code-Blöcke.
                for (bi, region) in ml.code_regions().iter().enumerate() {
                    let btn = Rect::new(
                        body_origin.0 + region.button.x,
                        body_origin.1 + region.button.y,
                        region.button.w,
                        region.button.h,
                    );
                    let hover =
                        !modal && btn.contains(input.mouse.0, input.mouse.1) && in_list(input.mouse.1);
                    let copied = feedback_block == Some(bi);
                    if hover {
                        copy_hover = true;
                    }
                    if hover || copied {
                        r.fill_round_rect(btn, 5.0, tk.bg_panel);
                    }
                    let icon = if copied { Icon::Check } else { Icon::Copy };
                    let color = if copied {
                        tk.text_mine
                    } else if hover {
                        tk.text
                    } else {
                        tk.text_muted
                    };
                    r.draw_icon(icon, btn, color);
                    if hover && input.mouse_pressed {
                        copy_click = Some((mid, bi, region.code.clone()));
                    }
                }
            }
            // Opacity zurücksetzen; Zusatz-Infos voll deckend.
            r.set_opacity(1.0);
            if failed {
                let hint = "· nicht zugestellt";
                let (hx, hy) = if group_start {
                    (info_x, top + tiny_dy)
                } else {
                    let hw = r.measure_text(hint, typo.tiny(), None).0;
                    ((vw - PAD_X - hw).max(ax), top + tiny_dy)
                };
                r.draw_text(hint, (hx, hy), typo.tiny(), tk.text_error, None);
            } else if row_hover && !group_start {
                // Uhrzeit einer Folgenachricht beim Hover (rechtsbündig).
                let time = fmt_time(m.created_at);
                let tw = r.measure_text(&time, typo.micro(), None).0;
                r.draw_text(
                    &time,
                    ((vw - PAD_X - tw).max(ax), top),
                    typo.micro(),
                    tk.text_muted,
                    None,
                );
            }
        }
        r.set_clip(None);

        // Auto-hide-Scrollbar zeichnen (dünner, gerundeter Thumb am rechten Rand).
        if max_scroll > 0.0 && self.sb_alpha > 0.01 {
            let thumb_h = (list_h / total * list_h).clamp(SB_MIN_THUMB, list_h);
            let travel = (list_h - thumb_h).max(0.0);
            let thumb_y = list_top + self.scroll / max_scroll * travel;
            let mut c = tk.text_muted;
            c.a = (self.sb_alpha * 200.0) as u8;
            r.fill_round_rect(
                Rect::new(vw - SB_W - SB_MARGIN, thumb_y, SB_W, thumb_h),
                SB_W * 0.5,
                c,
            );
        }

        // Klick auf einen Copy-Button → Code in die Zwischenablage + Rückmeldung.
        if let Some((mid, bi, code)) = copy_click {
            r.set_clipboard(&code);
            self.copy_feedback = Some((mid, bi, 1.6));
        }

        // Composer-Hintergrund (Toolbar + Eingabefeld).
        r.fill_rect(
            Rect::new(content_x, list_bottom, vw - content_x, composer_region_h),
            tk.bg_header,
        );

        // FPS-Overlay (klein, direkt über der Composer-Region).
        let fps = if input.dt > 0.0 { 1.0 / input.dt } else { 0.0 };
        self.fps_ema = if self.fps_ema == 0.0 {
            fps
        } else {
            self.fps_ema * 0.9 + fps * 0.1
        };
        r.draw_text(
            &format!("{:.0} fps · {} msgs", self.fps_ema, n),
            (content_x + PAD_X, list_bottom - 16.0),
            typo.micro(),
            tk.text_muted,
            None,
        );

        // --- Anruf-Banner (über der Composer-Region) ---
        if call_banner {
            let count = self
                .current
                .and_then(|id| self.channel_calls.get(&id))
                .copied()
                .unwrap_or(0);
            let banner_rect =
                Rect::new(content_x + 12.0, list_bottom + 4.0, vw - content_x - 24.0, banner_h - 8.0);
            r.fill_round_rect(banner_rect, 8.0, tk.bg_button);
            let dot = Rect::new(
                banner_rect.x + 12.0,
                banner_rect.y + banner_rect.h * 0.5 - 4.0,
                8.0,
                8.0,
            );
            r.fill_round_rect(dot, 4.0, tk.status_active);
            let lh = r.line_height(font);
            r.draw_text(
                &format!("Anruf läuft · {count} Teilnehmer"),
                (banner_rect.x + 28.0, list_bottom + (banner_h - lh) * 0.5),
                font,
                tk.text,
                None,
            );
        }

        // --- Hintergrund-UI: immer zeichnen, damit der Dialog-Backdrop den
        // (abgedunkelten) Chat dahinter durchscheinen lässt. Bei offenem Dialog
        // wird der Hintergrund mit neutralisierter Eingabe gezeichnet (keine
        // Interaktion), sodass nichts „durch" das Modal hindurch klickbar ist. ---
        let neutered_input: FrameInput;
        let ui_input: &FrameInput = if modal {
            neutered_input = FrameInput {
                dt: 0.0,
                scroll_y: 0.0,
                viewport: input.viewport,
                cpu_ms: input.cpu_ms,
                mouse: (-1.0, -1.0),
                mouse_down: false,
                mouse_pressed: false,
                mouse_released: false,
                text: String::new(),
                keys: Vec::new(),
                paste: None,
            };
            &neutered_input
        } else {
            input
        };
        {
            let mut open: Option<ChannelId> = None;
            let mut add_channel = false;
            let mut show_members = false;
            let mut open_settings = false;
            // Anruf-Aktionen (nach dem Ui-Block ausgewertet).
            let mut start_audio = false;
            let mut start_video = false;
            let mut join_call = false;
            // Pulsphase fürs grüne Call-Icon (≈0.8 Hz, framerate-unabhängig).
            let call_pulse = (self.call_anim_t * 0.8).fract();
            // Auf-/Zuklappen der Sidebar-Gruppen (nach dem Ui-Block angewendet).
            let mut toggle_channels = false;
            let mut toggle_dms = false;
            // Toolbar-Aktionen, nach dem Ui-Block auf den Composer angewendet.
            let mut wrap_action: Option<(&'static str, &'static str)> = None;
            let mut line_action: Option<&'static str> = None;
            let drag: DragState;
            let submitted = {
                let mut ui = Ui::new(r, ui_input, &mut self.ui_state);
                ui.rail_button(0, Rect::new(10.0, 12.0, 44.0, 44.0), "M", true);
                ui.tooltip(self.server_name.as_deref().unwrap_or("modo"));

                // Einstellungen-Button (Zahnrad) unten in der Server-Rail.
                if ui.icon_button(
                    SETTINGS_BTN_ID,
                    Rect::new(10.0, vh - 56.0, 44.0, 44.0),
                    Icon::Settings,
                ) {
                    open_settings = true;
                }
                ui.tooltip("Einstellungen");

                // „Mitglieder" rechts im Main-Header.
                if ui.icon_button(
                    MEMBERS_BTN_ID,
                    Rect::new(vw - 40.0, 8.0, 28.0, 28.0),
                    Icon::Users,
                ) {
                    show_members = true;
                }
                ui.tooltip("Mitglieder verwalten");

                // Anruf-Buttons im Header (Sprach-/Videoanruf starten/beitreten).
                if self.current.is_some() {
                    if ui.icon_button(
                        CALL_VIDEO_ID,
                        Rect::new(vw - 76.0, 8.0, 28.0, 28.0),
                        Icon::Video,
                    ) {
                        start_video = true;
                    }
                    ui.tooltip("Videoanruf starten");
                    if ui.icon_button(
                        CALL_AUDIO_ID,
                        Rect::new(vw - 112.0, 8.0, 28.0, 28.0),
                        Icon::Phone,
                    ) {
                        start_audio = true;
                    }
                    ui.tooltip("Sprachanruf starten");
                }

                // „Beitreten"-Button im Anruf-Banner (über der Composer-Region).
                if call_banner {
                    let join_rect = Rect::new(
                        vw - 122.0,
                        list_bottom + (banner_h - 28.0) * 0.5,
                        100.0,
                        28.0,
                    );
                    if ui.button(JOIN_CALL_ID, join_rect, "Beitreten") {
                        join_call = true;
                    }
                }

                // Sidebar: zwei aufklappbare Gruppen — Channels und Direktnachrichten.
                let chans: Vec<&ChannelDto> = self
                    .channels
                    .iter()
                    .filter(|c| c.kind == ChannelKind::Channel)
                    .collect();
                let dms: Vec<&ChannelDto> = self
                    .channels
                    .iter()
                    .filter(|c| c.kind == ChannelKind::Dm)
                    .collect();

                let group_x = RAIL_W + 6.0;
                let group_w = self.sidebar_w - 12.0;
                let mut y = HEADER_H + 8.0;

                // --- Gruppe „Channels" ---
                let (tgl, plus) = ui.group_header(
                    CHANNELS_HEADER_ID,
                    ADD_CHANNEL_ID,
                    "Channel hinzufügen",
                    Rect::new(group_x, y, group_w, 26.0),
                    "Channels",
                    !self.channels_collapsed,
                );
                if tgl {
                    toggle_channels = true;
                }
                if plus {
                    add_channel = true;
                }
                y += 30.0;
                if !self.channels_collapsed {
                    for (idx, ch) in chans.iter().enumerate() {
                        let rect = Rect::new(group_x, y, group_w, 30.0);
                        let selected = self.current == Some(ch.id);
                        // Grün pulsierend, wenn in diesem Channel ein Call läuft.
                        let status = if self.channel_calls.contains_key(&ch.id) {
                            ItemStatus::Pulse {
                                color: tk.status_active,
                                phase: call_pulse,
                            }
                        } else {
                            ItemStatus::None
                        };
                        if ui.list_item_with_status(
                            1000 + idx as u64,
                            rect,
                            &format!("# {}", ch.name),
                            selected,
                            status,
                        ) {
                            open = Some(ch.id);
                        }
                        y += 32.0;
                    }
                }

                // --- Gruppe „Direktnachrichten" ---
                y += 8.0;
                let (tgl, _plus) = ui.group_header(
                    DMS_HEADER_ID,
                    DMS_ADD_ID,
                    "Bald verfügbar",
                    Rect::new(group_x, y, group_w, 26.0),
                    "Direktnachrichten",
                    !self.dms_collapsed,
                );
                if tgl {
                    toggle_dms = true;
                }
                // Der „+" der DM-Gruppe ist bewusst noch ohne Funktion.
                y += 30.0;
                if !self.dms_collapsed {
                    if dms.is_empty() {
                        ui.label(
                            (group_x + 24.0, y + 6.0),
                            "Noch keine Direktnachrichten",
                            tk.text_muted,
                        );
                    } else {
                        for (idx, ch) in dms.iter().enumerate() {
                            let rect = Rect::new(group_x, y, group_w, 30.0);
                            let selected = self.current == Some(ch.id);
                            // Pulsierend grün bei laufendem Call; sonst statischer
                            // Punkt, wenn der DM-Partner gerade in einem Call ist.
                            let partner_busy = self
                                .dm_partner
                                .get(&ch.id)
                                .map(|p| self.busy_users.contains(p))
                                .unwrap_or(false);
                            let status = if self.channel_calls.contains_key(&ch.id) {
                                ItemStatus::Pulse {
                                    color: tk.status_active,
                                    phase: call_pulse,
                                }
                            } else if partner_busy {
                                ItemStatus::Dot {
                                    color: tk.status_active,
                                }
                            } else {
                                ItemStatus::None
                            };
                            if ui.list_item_with_status(
                                2000 + idx as u64,
                                rect,
                                &ch.name,
                                selected,
                                status,
                            ) {
                                open = Some(ch.id);
                            }
                            y += 32.0;
                        }
                    }
                }

                // Zieh-Griff an der Sidebar-Kante (vor dem Composer auswerten,
                // damit `drag` für den Move nach dem Block bereitsteht).
                drag = ui.drag_handle(
                    DRAG_ID,
                    Rect::new(content_x - HANDLE_HIT * 0.5, 0.0, HANDLE_HIT, vh),
                );

                // --- Formatier-Toolbar (Lucide-Icons + Tooltips) ---
                let by = toolbar_top + 3.0;
                let bh = 26.0;
                let bw = 30.0;
                let gap = 3.0;
                let mut bx = content_x + 12.0;
                let mut tool = |ui: &mut Ui, idx: u64, icon: Icon, tip: &str| {
                    let hit = ui.icon_button(TOOLBAR_ID + idx, Rect::new(bx, by, bw, bh), icon);
                    ui.tooltip(tip);
                    bx += bw + gap;
                    hit
                };
                if tool(&mut ui, 0, Icon::Bold, "Fett") {
                    wrap_action = Some(("**", "**"));
                }
                if tool(&mut ui, 1, Icon::Italic, "Kursiv") {
                    wrap_action = Some(("*", "*"));
                }
                if tool(&mut ui, 2, Icon::Strikethrough, "Durchgestrichen") {
                    wrap_action = Some(("~~", "~~"));
                }
                if tool(&mut ui, 3, Icon::Code, "Inline-Code") {
                    wrap_action = Some(("`", "`"));
                }
                if tool(&mut ui, 4, Icon::CodeBlock, "Codeblock") {
                    wrap_action = Some(("```\n", "\n```"));
                }
                if tool(&mut ui, 5, Icon::Link, "Link einfügen") {
                    wrap_action = Some(("[", "](url)"));
                }
                if tool(&mut ui, 6, Icon::List, "Aufzählung") {
                    line_action = Some("- ");
                }
                if tool(&mut ui, 7, Icon::ListOrdered, "Nummerierte Liste") {
                    line_action = Some("1. ");
                }
                if tool(&mut ui, 8, Icon::Quote, "Zitat") {
                    line_action = Some("> ");
                }

                // --- Composer-Karte: Eingabe + Leerzeile + Senden-Zeile ---
                let comp_rect = Rect::new(
                    content_x + 12.0,
                    toolbar_top + TOOLBAR_H + 2.0,
                    comp_rect_w,
                    card_h,
                );
                let placeholder =
                    format!("Nachricht an #{channel_name} …  (Enter sendet, Shift+Enter neue Zeile)");
                // Zuerst der Composer (zeichnet den Karten-Hintergrund über die volle
                // Höhe), danach der Senden-Button obendrauf in der reservierten Zeile.
                let submitted = ui
                    .composer(
                        COMPOSER_ID,
                        comp_rect,
                        composer_bottom_inset,
                        &mut self.composer,
                        &placeholder,
                    )
                    .submitted;
                let send_btn = Rect::new(
                    comp_rect.x + comp_rect.w - SEND_BTN_W - 10.0,
                    comp_rect.y + comp_rect.h - SEND_ROW_H + (SEND_ROW_H - SEND_BTN_H) * 0.5,
                    SEND_BTN_W,
                    SEND_BTN_H,
                );
                let send_enabled = !self.composer.is_empty();
                let send_clicked = ui.send_button(SEND_ID, send_btn, "Senden", send_enabled);
                ui.tooltip("Nachricht senden  ·  Enter");
                submitted || send_clicked
            };

            // Drag → Breite aktualisieren + beim Loslassen persistieren.
            if drag.dragging {
                self.sidebar_w = clamp_sidebar(drag.mouse_x - RAIL_W);
            }
            if drag.released {
                self.persist_prefs();
            }
            let cursor = if drag.hovering || drag.dragging {
                Cursor::ResizeH
            } else if link_hover.is_some() || copy_hover {
                Cursor::Pointer
            } else {
                Cursor::Arrow
            };
            r.set_cursor(cursor);
            // Akzent-Linie, solange der Griff gehovert/aktiv ist.
            if drag.hovering || drag.dragging {
                r.fill_rect(Rect::new(content_x - 1.0, 0.0, 2.0, vh), tk.accent.base());
            }

            // Klick auf einen Link → im Browser öffnen.
            if ui_input.mouse_pressed {
                if let Some(href) = &link_hover {
                    open_url(href);
                }
            }

            // Toolbar-Aktion anwenden und Fokus zurück auf den Composer.
            if let Some((p, s)) = wrap_action {
                self.composer.wrap_selection(p, s);
                self.ui_state.focus(COMPOSER_ID);
            }
            if let Some(p) = line_action {
                self.composer.toggle_line_prefix(p);
                self.ui_state.focus(COMPOSER_ID);
            }

            if toggle_channels {
                self.channels_collapsed = !self.channels_collapsed;
                self.persist_prefs();
            }
            if toggle_dms {
                self.dms_collapsed = !self.dms_collapsed;
                self.persist_prefs();
            }
            if add_channel {
                self.open_add(Overlay::Create);
            }
            if show_members {
                self.open_members();
            }
            if open_settings {
                self.open_settings();
            }
            // Anruf starten/beitreten (Header-Buttons bzw. Banner).
            if let Some(id) = self.current {
                if start_audio || join_call {
                    self.start_call(id, false);
                } else if start_video {
                    self.start_call(id, true);
                }
            }
            if let Some(id) = open {
                if self.current != Some(id) {
                    self.open_channel(id);
                    self.ui_state.focus(COMPOSER_ID);
                }
            }
            if submitted && !self.composer.is_empty() {
                if let (Some(cid), Some(uid)) = (self.current, self.my_id) {
                    let body = self.composer.take();
                    // Optimistisch: Nachricht sofort lokal einfügen (temporäre ID =
                    // client_msg_id) und gedimmt anzeigen, bis der Server bestätigt.
                    let id = MessageId::generate();
                    self.messages.push(MessageDto {
                        id,
                        channel_id: cid,
                        author_id: uid,
                        author_name: None,
                        body: body.clone(),
                        thread_parent_id: None,
                        created_at: now_millis(),
                        edited_at: None,
                        reply_count: 0,
                        reactions: Vec::new(),
                        attachments: Vec::new(),
                    });
                    self.pending.insert(id, PendingMsg::new());
                    self.dirty = true;
                    self.stick_bottom = true;
                    self.core.dispatch(Command::SendMessage {
                        channel_id: cid,
                        body,
                        client_msg_id: id.as_uuid(),
                    });
                }
            }
        }

        // --- Aktive-Call-Ansicht (Kacheln + Steuerung) über dem Listenbereich ---
        let show_call = self
            .active_call
            .as_ref()
            .map(|c| Some(c.channel_id) == self.current)
            .unwrap_or(false);
        if show_call && !modal {
            let region = Rect::new(
                content_x,
                list_top,
                vw - content_x,
                (list_bottom - list_top).max(0.0),
            );
            self.draw_active_call(input, r, region);
        }

        // Modaler Dialog über dem (jetzt abgedunkelten) Chat-Hintergrund.
        if modal {
            r.set_cursor(Cursor::Arrow);
            self.draw_overlay(input, r);
        }

        // --- Eingehender-Anruf-Dialog + Klingeln (nur DM) ---
        r.play_ringtone(self.incoming_call.is_some());
        if self.incoming_call.is_some() {
            self.draw_incoming_call(input, r);
        }
    }

    /// Zeichnet die aktive-Call-Ansicht: entfernte Teilnehmer als Kacheln
    /// (Video-Frame oder Avatar-Initiale, Sprech-/Mute-Indikatoren) plus eine
    /// Steuerleiste (Mikro, Kamera, Auflegen).
    fn draw_active_call(&mut self, input: &FrameInput, r: &mut dyn Renderer, region: Rect) {
        let tk = *r.tokens();
        let typo = *r.typography();
        let Some(call) = self.active_call.as_ref() else {
            return;
        };
        let mic_on = call.mic_enabled;
        let cam_on = call.camera_enabled;
        // Teilnehmer-Kacheln: ich selbst + alle entfernten.
        let participants: Vec<ParticipantInfo> = call.participants.clone();

        // Panel-Hintergrund.
        r.fill_rect(region, tk.bg_panel);

        let ctrl_h = 56.0;
        let tiles_area = Rect::new(
            region.x + 12.0,
            region.y + 12.0,
            region.w - 24.0,
            (region.h - ctrl_h - 24.0).max(40.0),
        );

        // Kachelraster (≈ quadratisch). Selbst-Kachel zuerst.
        let mut tiles: Vec<(String, Option<&ParticipantInfo>)> = Vec::new();
        tiles.push(("Du".to_string(), None));
        for p in &participants {
            let name = if p.name.is_empty() {
                self.user_label_from_identity(&p.identity)
            } else {
                p.name.clone()
            };
            tiles.push((name, Some(p)));
        }
        let n = tiles.len().max(1);
        let cols = (n as f32).sqrt().ceil() as usize;
        let rows = n.div_ceil(cols);
        let gap = 8.0;
        let tw = (tiles_area.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = (tiles_area.h - gap * (rows as f32 - 1.0)) / rows as f32;
        let mut buf: Vec<u8> = Vec::new();
        for (i, (name, info)) in tiles.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let tile = Rect::new(
                tiles_area.x + col as f32 * (tw + gap),
                tiles_area.y + row as f32 * (th + gap),
                tw.max(20.0),
                th.max(20.0),
            );
            r.fill_round_rect(tile, 10.0, tk.bg_input);

            let mut drew_video = false;
            if let Some(p) = info {
                if p.has_video {
                    if let Some((gen, w, h)) =
                        self.media_frames.read_latest(&p.identity, &mut buf)
                    {
                        let key = identity_key(&p.identity);
                        r.draw_video_frame(key, gen, tile, w, h, &buf);
                        drew_video = true;
                    }
                }
            }
            if !drew_video {
                // Avatar-Initiale zentriert.
                let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                let (iw, ih) = r.measure_text(&initial, typo.header(), None);
                r.draw_text(
                    &initial,
                    (
                        tile.x + (tile.w - iw) * 0.5,
                        tile.y + (tile.h - ih) * 0.5 - 6.0,
                    ),
                    typo.header(),
                    tk.text_muted,
                    None,
                );
            }

            // Sprech-Indikator: grüner Rahmen.
            if info.map(|p| p.speaking).unwrap_or(false) {
                let b = 2.0;
                r.fill_rect(Rect::new(tile.x, tile.y, tile.w, b), tk.status_active);
                r.fill_rect(Rect::new(tile.x, tile.y + tile.h - b, tile.w, b), tk.status_active);
                r.fill_rect(Rect::new(tile.x, tile.y, b, tile.h), tk.status_active);
                r.fill_rect(Rect::new(tile.x + tile.w - b, tile.y, b, tile.h), tk.status_active);
            }

            // Name unten links + Mute-Badge.
            let muted = info.map(|p| p.mic_muted).unwrap_or(!mic_on && info.is_none());
            r.draw_text(
                name,
                (tile.x + 8.0, tile.y + tile.h - 20.0),
                typo.micro(),
                tk.text,
                None,
            );
            if muted {
                r.draw_icon(
                    Icon::MicOff,
                    Rect::new(tile.x + tile.w - 24.0, tile.y + tile.h - 24.0, 16.0, 16.0),
                    tk.text_muted,
                );
            }
        }

        // Steuerleiste (mittig unten): Mikro, Kamera, Auflegen.
        let cy = region.y + region.h - ctrl_h + (ctrl_h - 36.0) * 0.5;
        let cx = region.x + region.w * 0.5;
        let (mut toggle_mic, mut toggle_cam, mut hangup) = (false, false, false);
        {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            if ui.icon_button(
                CALL_MIC_ID,
                Rect::new(cx - 58.0, cy, 36.0, 36.0),
                if mic_on { Icon::Mic } else { Icon::MicOff },
            ) {
                toggle_mic = true;
            }
            ui.tooltip(if mic_on { "Mikrofon aus" } else { "Mikrofon an" });
            if ui.icon_button(
                CALL_CAM_ID,
                Rect::new(cx - 18.0, cy, 36.0, 36.0),
                if cam_on { Icon::Video } else { Icon::VideoOff },
            ) {
                toggle_cam = true;
            }
            ui.tooltip(if cam_on { "Kamera aus" } else { "Kamera an" });
            if ui.icon_button(CALL_HANGUP_ID, Rect::new(cx + 22.0, cy, 36.0, 36.0), Icon::PhoneOff) {
                hangup = true;
            }
            ui.tooltip("Auflegen");
        }
        if toggle_mic {
            if let Some(c) = self.active_call.as_mut() {
                c.mic_enabled = !c.mic_enabled;
                self.media.send(MediaCommand::SetMicEnabled(c.mic_enabled));
            }
        }
        if toggle_cam {
            if let Some(c) = self.active_call.as_mut() {
                c.camera_enabled = !c.camera_enabled;
                self.media.send(MediaCommand::SetCameraEnabled(c.camera_enabled));
            }
        }
        if hangup {
            self.hangup();
        }
    }

    /// Anzeigename zu einer LiveKit-Identity (= `UserId`-String).
    fn user_label_from_identity(&self, identity: &str) -> String {
        identity
            .parse::<UserId>()
            .ok()
            .map(|id| self.user_label(id))
            .unwrap_or_else(|| identity.to_string())
    }

    /// Zeichnet den eingehenden-Anruf-Dialog (Annehmen/Ablehnen).
    fn draw_incoming_call(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let Some(inc) = self.incoming_call.as_ref() else {
            return;
        };
        let channel_id = inc.channel_id;
        let video = inc.video;
        let title = if video {
            "Eingehender Videoanruf"
        } else {
            "Eingehender Anruf"
        };
        let body_text = format!("{} ruft an …", inc.from_name);
        let text_color = r.tokens().text;

        let (accept, decline);
        {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            let dlg = Dialog {
                title,
                width: 360.0,
                height: 170.0,
                status: "",
                status_error: false,
                dismiss_on_backdrop: false,
            };
            let resp = ui.dialog(OVERLAY_ID, &dlg, |ui, body| {
                ui.label((body.x, body.y + 6.0), &body_text, text_color);
                let by = body.y + body.h - 36.0;
                let dec = ui.button(
                    INCOMING_DECLINE_ID,
                    Rect::new(body.x, by, 120.0, 32.0),
                    "Ablehnen",
                );
                let acc = ui.send_button(
                    INCOMING_ACCEPT_ID,
                    Rect::new(body.x + body.w - 130.0, by, 130.0, 32.0),
                    "Annehmen",
                    true,
                );
                (acc, dec)
            });
            let (acc, dec) = resp.inner;
            accept = acc;
            decline = dec || resp.closed;
        }
        if accept {
            self.incoming_call = None;
            self.core
                .dispatch(Command::AcceptCall { channel_id, video });
        } else if decline {
            self.incoming_call = None;
            self.core.dispatch(Command::DeclineCall { channel_id });
        }
    }

    /// Wählt den aktiven modalen Dialog aus; Hintergrund, Panel und Chrome
    /// zeichnet das wiederverwendbare [`Ui::dialog`]-Widget.
    fn draw_overlay(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        match self.overlay {
            Overlay::Create | Overlay::Browse => self.draw_add_overlay(input, r),
            Overlay::Members => self.draw_members_overlay(input, r),
            Overlay::Settings => self.draw_settings_overlay(input, r),
            Overlay::None => {}
        }
    }

    /// Dialog „Channel hinzufügen" mit Tabs Erstellen/Beitreten.
    fn draw_add_overlay(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let tk = *r.tokens();
        let create_active = self.overlay == Overlay::Create;
        let mut switch: Option<Overlay> = None;
        let mut do_create = false;
        let mut join: Option<ChannelId> = None;

        let closed = {
            let dlg = Dialog {
                title: "Channel hinzufügen",
                width: 460.0,
                height: 380.0,
                status: &self.overlay_status,
                status_error: self.overlay_error,
                dismiss_on_backdrop: true,
            };
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.dialog(OVERLAY_ID, &dlg, |ui, body| {
                // Tabs.
                if ui.button(7001, Rect::new(body.x, body.y, 120.0, 30.0), "Erstellen") {
                    switch = Some(Overlay::Create);
                }
                if ui.button(7002, Rect::new(body.x + 128.0, body.y, 120.0, 30.0), "Beitreten") {
                    switch = Some(Overlay::Browse);
                }

                let body_y = body.y + 48.0;
                if create_active {
                    ui.label((body.x, body_y), "Name", tk.text_muted);
                    let s1 = ui.text_input(
                        7010,
                        Rect::new(body.x, body_y + 20.0, body.w, 32.0),
                        &mut self.new_chan_name,
                        "z. B. marketing",
                    );
                    ui.label((body.x, body_y + 62.0), "Thema (optional)", tk.text_muted);
                    let s2 = ui.text_input(
                        7011,
                        Rect::new(body.x, body_y + 82.0, body.w, 32.0),
                        &mut self.new_chan_topic,
                        "Worum geht's?",
                    );
                    if ui.checkbox(
                        7012,
                        Rect::new(body.x, body_y + 124.0, body.w, 26.0),
                        "Privater Channel (nur per Einladung)",
                        self.new_chan_private,
                    ) {
                        self.new_chan_private = !self.new_chan_private;
                    }
                    if ui.button(
                        7013,
                        Rect::new(body.x, body_y + 162.0, body.w, 36.0),
                        "Channel erstellen",
                    ) || s1
                        || s2
                    {
                        do_create = true;
                    }
                } else if self.browse.is_empty() {
                    ui.label(
                        (body.x, body_y + 6.0),
                        "Keine öffentlichen Channels gefunden.",
                        tk.text_muted,
                    );
                } else {
                    for (idx, ch) in self.browse.iter().enumerate().take(8) {
                        let ry = body_y + idx as f32 * 34.0;
                        let already = self.channels.iter().any(|c| c.id == ch.id);
                        ui.label((body.x, ry + 8.0), &format!("# {}", ch.name), tk.text);
                        if already {
                            ui.label((body.x + body.w - 96.0, ry + 8.0), "beigetreten", tk.text_muted);
                        } else if ui.button(
                            7100 + idx as u64,
                            Rect::new(body.x + body.w - 100.0, ry, 100.0, 28.0),
                            "Beitreten",
                        ) {
                            join = Some(ch.id);
                        }
                    }
                }
            })
            .closed
        };

        if closed {
            self.close_overlay();
        } else if let Some(t) = switch {
            if t != self.overlay {
                self.open_add(t);
            }
        } else if let Some(id) = join {
            self.overlay_status = "trete bei …".to_string();
            self.overlay_error = false;
            self.core.dispatch(Command::JoinChannel(id));
        } else if do_create {
            let name = self.new_chan_name.text().trim().to_string();
            if name.is_empty() {
                self.overlay_status = "Bitte einen Namen eingeben".to_string();
                self.overlay_error = true;
            } else {
                let t = self.new_chan_topic.text().trim().to_string();
                let topic = (!t.is_empty()).then_some(t);
                self.overlay_status = "erstelle …".to_string();
                self.overlay_error = false;
                self.core.dispatch(Command::CreateChannel {
                    name,
                    topic,
                    is_private: self.new_chan_private,
                });
            }
        }
    }

    /// Dialog „Mitglieder" — Mitglieder anzeigen/entfernen und Personen einladen.
    fn draw_members_overlay(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let tk = *r.tokens();
        let cname = self
            .current
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let title = format!("Mitglieder · #{cname}");

        let mut remove: Option<UserId> = None;
        let mut add: Option<UserId> = None;

        let closed = {
            let dlg = Dialog {
                title: &title,
                width: 480.0,
                height: 470.0,
                status: &self.overlay_status,
                status_error: self.overlay_error,
                dismiss_on_backdrop: true,
            };
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.dialog(OVERLAY_ID, &dlg, |ui, body| {
                // Aktuelle Mitglieder.
                ui.label((body.x, body.y), "Im Channel", tk.text_muted);
                for (idx, m) in self.members.iter().enumerate().take(5) {
                    let ry = body.y + 22.0 + idx as f32 * 30.0;
                    let who = m
                        .user
                        .display_name
                        .clone()
                        .unwrap_or_else(|| m.user.username.clone());
                    let role = if m.role == "owner" { "  · Owner" } else { "" };
                    ui.label((body.x, ry + 6.0), &format!("{who}{role}"), tk.text);
                    if ui.button(
                        7200 + idx as u64,
                        Rect::new(body.x + body.w - 100.0, ry, 100.0, 26.0),
                        "Entfernen",
                    ) {
                        remove = Some(m.user.id);
                    }
                }

                // Personen hinzufügen (Nutzer, die noch nicht Mitglied sind).
                let add_y = body.y + 22.0 + 5.0 * 30.0 + 20.0;
                ui.label((body.x, add_y), "Person hinzufügen", tk.text_muted);
                let mut shown = 0u64;
                for u in &self.users {
                    if self.members.iter().any(|m| m.user.id == u.id) {
                        continue;
                    }
                    if shown >= 5 {
                        break;
                    }
                    let ry = add_y + 22.0 + shown as f32 * 30.0;
                    let who = u
                        .display_name
                        .clone()
                        .unwrap_or_else(|| u.username.clone());
                    ui.label((body.x, ry + 6.0), &format!("@{who}"), tk.text);
                    if ui.button(
                        7300 + shown,
                        Rect::new(body.x + body.w - 100.0, ry, 100.0, 26.0),
                        "Hinzufügen",
                    ) {
                        add = Some(u.id);
                    }
                    shown += 1;
                }
                if shown == 0 {
                    ui.label(
                        (body.x, add_y + 28.0),
                        "Alle Nutzer sind bereits Mitglied.",
                        tk.text_muted,
                    );
                }
            })
            .closed
        };

        if closed {
            self.close_overlay();
        } else if let (Some(cid), Some(uid)) = (self.current, remove) {
            self.overlay_status = "entferne …".to_string();
            self.overlay_error = false;
            self.core.dispatch(Command::RemoveMember {
                channel_id: cid,
                user_id: uid,
            });
        } else if let (Some(cid), Some(uid)) = (self.current, add) {
            self.overlay_status = "füge hinzu …".to_string();
            self.overlay_error = false;
            self.core.dispatch(Command::AddMember {
                channel_id: cid,
                user_id: uid,
            });
        }
    }

    /// Einstellungen-Dialog mit vertikalen Tabs. Nur „Erscheinungsbild" ist
    /// funktional (Schriftart/-größe, Farbmodus, Farbschema — sofort wirksam und
    /// persistiert); die übrigen Tabs sind Platzhalter.
    fn draw_settings_overlay(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let tk = *r.tokens();
        let cur = self.appearance;
        let cur_tab = self.settings_tab;
        // Akzent-Vorschau jedes Schemas im aktuell aufgelösten Modus (für die Swatches).
        let eff = resolve_mode(cur.mode, r);
        let scheme_fills: Vec<Fill> = Scheme::ALL
            .iter()
            .map(|s| build_tokens(*s, eff).accent)
            .collect();

        let mut switch_tab: Option<SettingsTab> = None;
        let mut new_scheme: Option<Scheme> = None;
        let mut new_mode: Option<Mode> = None;
        let mut new_family: Option<FontChoice> = None;
        let mut new_size: Option<f32> = None;

        let closed = {
            // Größe responsiv zum Fenster (logische px), mit Min/Max-Grenzen.
            // Die Dialog-Utility zentriert und klemmt zusätzlich auf Viewport−40.
            let vw = input.viewport.0 as f32;
            let vh = input.viewport.1 as f32;
            // Sidebar-Breite ans breiteste Tab-Label anpassen, damit lange Labels
            // („Nachrichten und Medien") nicht über die Tab-Leiste hinauslaufen.
            // Misst bei der eingestellten Schriftgröße; 12px Pad links wie in
            // `list_item`/`draw_left`, 16px Luft rechts vor dem Divider.
            let tab_font = r.typography().body();
            let tabbar_w = SettingsTab::ALL
                .iter()
                .map(|t| r.measure_text(t.label(), tab_font, None).0)
                .fold(0.0_f32, f32::max)
                + 12.0
                + 16.0;
            let dlg = Dialog {
                title: "Einstellungen",
                width: (vw * 0.85).clamp(720.0, 1240.0),
                height: (vh * 0.85).clamp(600.0, 860.0),
                status: "",
                status_error: false,
                dismiss_on_backdrop: true,
            };
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.dialog(OVERLAY_ID, &dlg, |ui, body| {
                // --- Vertikale Tab-Leiste links ---
                for (i, tab) in SettingsTab::ALL.iter().enumerate() {
                    let rect = Rect::new(body.x, body.y + i as f32 * 38.0, tabbar_w, 32.0);
                    if ui.list_item(SETTINGS_TAB_ID + i as u64, rect, tab.label(), *tab == cur_tab) {
                        switch_tab = Some(*tab);
                    }
                }
                ui.divider(Rect::new(body.x + tabbar_w + 8.0, body.y, 1.0, body.h));

                // --- Inhaltsbereich rechts ---
                let content = Rect::new(
                    body.x + tabbar_w + 24.0,
                    body.y,
                    (body.w - tabbar_w - 24.0).max(0.0),
                    body.h,
                );
                if cur_tab != SettingsTab::Appearance {
                    ui.label_centered(content, "Noch nicht implementiert", tk.text_muted);
                    return;
                }

                let cx = content.x;
                let mut cy = content.y;
                let bw = 108.0;
                let gap = 8.0;

                // Schriftart.
                ui.label((cx, cy), "Schriftart", tk.text_muted);
                cy += 22.0;
                for (i, fc) in FontChoice::ALL.iter().enumerate() {
                    let rect = Rect::new(cx, cy, content.w, 26.0);
                    if ui.list_item(
                        SETTINGS_FONT_ID + i as u64,
                        rect,
                        fc.label(),
                        *fc == cur.typo.family,
                    ) {
                        new_family = Some(*fc);
                    }
                    cy += 28.0;
                }
                cy += 16.0;

                // Schriftgröße (Segment-Reihe).
                ui.label((cx, cy), "Schriftgröße", tk.text_muted);
                cy += 22.0;
                for (i, (name, size)) in Typography::PRESETS.iter().enumerate() {
                    let rect = Rect::new(cx + i as f32 * (bw + gap), cy, bw, 30.0);
                    let sel = (cur.typo.base - *size).abs() < 0.5;
                    if ui.segmented_button(SETTINGS_SIZE_ID + i as u64, rect, name, sel) {
                        new_size = Some(*size);
                    }
                }
                cy += 30.0 + 22.0;

                // Farbmodus.
                ui.label((cx, cy), "Farbmodus", tk.text_muted);
                cy += 22.0;
                for (i, mode) in Mode::ALL.iter().enumerate() {
                    let rect = Rect::new(cx + i as f32 * (bw + gap), cy, bw, 30.0);
                    if ui.segmented_button(
                        SETTINGS_MODE_ID + i as u64,
                        rect,
                        mode.label(),
                        *mode == cur.mode,
                    ) {
                        new_mode = Some(*mode);
                    }
                }
                cy += 30.0 + 22.0;

                // Farbschema (Swatch-Grid; aktueller Name im Label).
                ui.label(
                    (cx, cy),
                    &format!("Farbschema — {}", cur.scheme.label()),
                    tk.text_muted,
                );
                cy += 24.0;
                let sw = 92.0;
                let sh = 44.0;
                let sgap = 12.0;
                let cols = (((content.w + sgap) / (sw + sgap)).floor().max(1.0)) as usize;
                for (i, scheme) in Scheme::ALL.iter().enumerate() {
                    let col = i % cols;
                    let row = i / cols;
                    let rect = Rect::new(
                        cx + col as f32 * (sw + sgap),
                        cy + row as f32 * (sh + sgap),
                        sw,
                        sh,
                    );
                    if ui.swatch(
                        SETTINGS_SCHEME_ID + i as u64,
                        rect,
                        &scheme_fills[i],
                        *scheme == cur.scheme,
                    ) {
                        new_scheme = Some(*scheme);
                    }
                }
            })
            .closed
        };

        if closed {
            self.close_overlay();
            return;
        }
        if let Some(t) = switch_tab {
            self.settings_tab = t;
        }
        let mut changed = false;
        if let Some(f) = new_family {
            if self.appearance.typo.family != f {
                self.appearance.typo.family = f;
                changed = true;
            }
        }
        if let Some(sz) = new_size {
            if (self.appearance.typo.base - sz).abs() > 0.5 {
                self.appearance.typo.base = sz;
                changed = true;
            }
        }
        if let Some(m) = new_mode {
            if self.appearance.mode != m {
                self.appearance.mode = m;
                changed = true;
            }
        }
        if let Some(s) = new_scheme {
            if self.appearance.scheme != s {
                self.appearance.scheme = s;
                changed = true;
            }
        }
        if changed {
            self.apply_appearance(r);
            self.persist_prefs();
        }
    }
}

impl App for DesktopApp {
    fn frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) -> bool {
        self.apply_events();
        self.apply_media_events();
        // Gespeichertes Erscheinungsbild einmalig in den Renderer übertragen (hier
        // ist der Renderer erstmals verfügbar). Spätere Änderungen laufen über den
        // Settings-Dialog.
        if !self.appearance_applied {
            self.apply_appearance(r);
            self.appearance_applied = true;
        }
        // Außerhalb des Chats immer der normale Zeiger (der Chat steuert die
        // Resize-Form selbst pro Frame).
        if self.screen != Screen::Chat {
            r.set_cursor(Cursor::Arrow);
        }
        match self.screen {
            Screen::Server => self.server_frame(input, r),
            Screen::Restoring => self.restoring_frame(input, r),
            Screen::Setup => self.setup_frame(input, r),
            Screen::Login => self.login_frame(input, r),
            Screen::Chat => self.chat_frame(input, r),
        }
        // Tooltips zuletzt zeichnen (über allem, inkl. Overlays).
        draw_tooltips(&mut self.ui_state, input, r);
        true
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MODO_LOG")
                .or_else(|_| tracing_subscriber::EnvFilter::try_from_default_env())
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    tracing::info!("modo desktop (M5) startet");

    let mut app = DesktopApp::new();
    if let Err(err) = modo_client_ui::run("modo", 1180, 820, &mut app) {
        tracing::error!(%err, "client beendet mit fehler");
        std::process::exit(1);
    }
}
