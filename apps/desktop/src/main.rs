//! modo Desktop-Client — M4 (echte Server-Anbindung).
//!
//! Login-Screen (Server-URL + Anmeldedaten) → nach Verbindung Channel-Liste vom
//! Server, Channel öffnen (Verlauf + Live-Abo), Composer sendet echt; eingehende
//! Nachrichten erscheinen live. Verbindung/Async läuft in `modo-client-core`.

use modo_client_core::{ClientCore, Command, CoreEvent};
use modo_client_ui::{App, Color, FrameInput, Key, Rect, Renderer, TextField, Ui, UiState};
use modo_protocol::{ChannelDto, ChannelId, MessageDto, UserId};

const BG: Color = Color::rgb(18, 20, 26);
const RAIL: Color = Color::rgb(28, 31, 38);
const CHANPANE: Color = Color::rgb(33, 36, 44);
const HEADER: Color = Color::rgb(24, 27, 34);
const COMPOSER_BAR: Color = Color::rgb(24, 27, 34);
const TEXT: Color = Color::rgb(220, 223, 228);
const AUTHOR: Color = Color::rgb(120, 170, 255);
const MINE: Color = Color::rgb(150, 230, 170);
const MUTED: Color = Color::rgb(140, 145, 155);
const ERRORC: Color = Color::rgb(240, 130, 130);

const RAIL_W: f32 = 64.0;
const CHAN_W: f32 = 200.0;
const HEADER_H: f32 = 44.0;
const COMPOSER_H: f32 = 56.0;
const FONT: f32 = 15.0;
const PAD_X: f32 = 16.0;
const ROW_GAP: f32 = 10.0;
const COMPOSER_ID: u64 = 5000;

enum Screen {
    Login,
    Chat,
}

struct Layout {
    width: f32,
    offsets: Vec<f32>,
}

struct DesktopApp {
    core: ClientCore,
    ui_state: UiState,
    screen: Screen,

    // Login
    url: TextField,
    user: TextField,
    pass: TextField,
    status: String,
    is_error: bool,
    focused_once: bool,

    // Chat
    my_id: Option<UserId>,
    channels: Vec<ChannelDto>,
    current: Option<ChannelId>,
    messages: Vec<MessageDto>,
    composer: TextField,
    layout: Layout,
    dirty: bool,
    scroll: f32,
    stick_bottom: bool,

    fps_ema: f32,
}

impl DesktopApp {
    fn new() -> Self {
        Self {
            core: ClientCore::new(),
            ui_state: UiState::default(),
            screen: Screen::Login,
            url: TextField::with_text("http://127.0.0.1:8080"),
            user: TextField::new(),
            pass: TextField::new(),
            status: "Mit einem modo-Server verbinden".to_string(),
            is_error: false,
            focused_once: false,
            my_id: None,
            channels: Vec::new(),
            current: None,
            messages: Vec::new(),
            composer: TextField::new(),
            layout: Layout {
                width: -1.0,
                offsets: Vec::new(),
            },
            dirty: true,
            scroll: 0.0,
            stick_bottom: true,
            fps_ema: 0.0,
        }
    }

    fn open_channel(&mut self, id: ChannelId) {
        self.current = Some(id);
        self.messages.clear();
        self.dirty = true;
        self.stick_bottom = true;
        self.core.dispatch(Command::OpenChannel(id));
    }

    fn apply_events(&mut self) {
        for ev in self.core.poll_events() {
            match ev {
                CoreEvent::Connecting => {
                    self.status = "verbinde …".to_string();
                    self.is_error = false;
                }
                CoreEvent::Connected { user } => {
                    self.my_id = Some(user.id);
                    self.status = format!("verbunden als @{}", user.username);
                    self.is_error = false;
                    self.screen = Screen::Chat;
                    self.core.dispatch(Command::LoadChannels);
                    // Nach einem Reconnect den aktiven Channel neu abonnieren.
                    if let Some(cid) = self.current {
                        self.core.dispatch(Command::OpenChannel(cid));
                    }
                }
                CoreEvent::ConnectFailed { error } => {
                    self.status = error;
                    self.is_error = true;
                    self.screen = Screen::Login;
                }
                CoreEvent::Disconnected => {
                    self.status = "Verbindung getrennt".to_string();
                    self.is_error = true;
                }
                CoreEvent::Channels(list) => {
                    self.channels = list;
                    if self.current.is_none() {
                        if let Some(first) = self.channels.first().map(|c| c.id) {
                            self.open_channel(first);
                        }
                    }
                }
                CoreEvent::History {
                    channel_id,
                    messages,
                } => {
                    if self.current == Some(channel_id) {
                        self.messages = messages;
                        self.dirty = true;
                        self.stick_bottom = true;
                    }
                }
                CoreEvent::MessageCreated(m) => {
                    if self.current == Some(m.channel_id) {
                        self.messages.push(m);
                        self.dirty = true;
                        self.stick_bottom = true;
                    }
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
                CoreEvent::Error(e) => {
                    self.status = e;
                    self.is_error = true;
                }
            }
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

    fn ensure_layout(&mut self, r: &mut dyn Renderer, wrap_w: f32) {
        if !self.dirty && (self.layout.width - wrap_w).abs() < 0.5 {
            return;
        }
        let author_h = r.line_height(FONT);
        let mut offsets = Vec::with_capacity(self.messages.len() + 1);
        let mut y = 0.0;
        for m in &self.messages {
            offsets.push(y);
            let (_, body_h) = r.measure_text(&m.body, FONT, Some(wrap_w));
            y += author_h + body_h + ROW_GAP;
        }
        offsets.push(y);
        self.layout = Layout {
            width: wrap_w,
            offsets,
        };
        self.dirty = false;
    }

    fn login_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        r.clear(BG);

        let fw = 380.0_f32;
        let fx = ((vw - fw) * 0.5).max(20.0);
        let mut y = (vh * 0.5 - 150.0).max(40.0);

        r.draw_text("modo", (fx, y), 28.0, TEXT, None);
        y += 50.0;

        let connect = {
            let mut ui = Ui::new(r, input, &mut self.ui_state);

            ui.label((fx, y), "Server-URL", MUTED);
            let s_url = ui.text_input(
                1,
                Rect::new(fx, y + 20.0, fw, 34.0),
                &mut self.url,
                "https://chat.example.com",
            );

            ui.label((fx, y + 64.0), "Benutzername oder Email", MUTED);
            let s_user =
                ui.text_input(2, Rect::new(fx, y + 84.0, fw, 34.0), &mut self.user, "anna");

            ui.label((fx, y + 128.0), "Passwort", MUTED);
            let s_pw = ui.password_input(3, Rect::new(fx, y + 148.0, fw, 34.0), &mut self.pass, "");

            let btn = ui.button(4, Rect::new(fx, y + 196.0, fw, 38.0), "Verbinden");
            btn || s_url || s_user || s_pw
        };

        if !self.focused_once {
            self.ui_state.focus(1);
            self.focused_once = true;
        }

        // Tab/Shift+Tab wechselt zwischen den Login-Feldern.
        let fields = [1u64, 2, 3];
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

        let color = if self.is_error { ERRORC } else { MUTED };
        r.draw_text(&self.status, (fx, y + 244.0), FONT - 1.0, color, None);

        if connect {
            let base_url = self.url.text().trim().to_string();
            let login = self.user.text().trim().to_string();
            let password = self.pass.text().to_string();
            if base_url.is_empty() || login.is_empty() || password.is_empty() {
                self.status = "Bitte URL, Benutzer und Passwort ausfüllen".to_string();
                self.is_error = true;
            } else {
                self.status = "verbinde …".to_string();
                self.is_error = false;
                self.core.dispatch(Command::Connect {
                    base_url,
                    login,
                    password,
                });
            }
        }
    }

    fn chat_frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) {
        let (vw, vh) = (input.viewport.0 as f32, input.viewport.1 as f32);
        let content_x = RAIL_W + CHAN_W;
        let wrap_w = (vw - content_x - PAD_X * 2.0).max(40.0);

        let channel_name = self
            .current
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "—".to_string());

        // Chrome
        r.clear(BG);
        r.fill_rect(Rect::new(0.0, 0.0, RAIL_W, vh), RAIL);
        r.fill_rect(Rect::new(RAIL_W, 0.0, CHAN_W, vh), CHANPANE);
        r.fill_rect(Rect::new(content_x, 0.0, vw - content_x, HEADER_H), HEADER);
        r.draw_text(
            &format!("# {channel_name}"),
            (content_x + PAD_X, 12.0),
            FONT + 1.0,
            TEXT,
            None,
        );
        let status_color = if self.is_error { ERRORC } else { MUTED };
        r.draw_text(
            &self.status,
            (RAIL_W + 12.0, 14.0),
            FONT - 3.0,
            status_color,
            None,
        );

        // Nachrichtenliste (variable Höhen)
        self.ensure_layout(r, wrap_w);
        let list_top = HEADER_H;
        let list_bottom = vh - COMPOSER_H;
        let list_h = (list_bottom - list_top).max(0.0);
        let total = self.layout.offsets.last().copied().unwrap_or(0.0);
        let max_scroll = (total - list_h).max(0.0);
        if self.stick_bottom {
            self.scroll = max_scroll;
            self.stick_bottom = false;
        }
        if input.mouse.0 >= content_x && input.mouse.1 < list_bottom {
            self.scroll = (self.scroll - input.scroll_y * 60.0).clamp(0.0, max_scroll);
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);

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
        let author_h = r.line_height(FONT);
        r.set_clip(Some(Rect::new(content_x, list_top, vw - content_x, list_h)));
        for i in first..last {
            let top = list_top + self.layout.offsets[i] - self.scroll;
            let m = &self.messages[i];
            let ax = content_x + PAD_X;
            let mine = Some(m.author_id) == self.my_id;
            let label = self.author_label(m);
            let suffix = if m.edited_at.is_some() {
                "  (bearbeitet)"
            } else {
                ""
            };
            r.draw_text(
                &format!("{label}{suffix}"),
                (ax, top + 4.0),
                FONT,
                if mine { MINE } else { AUTHOR },
                None,
            );
            r.draw_text(
                &m.body,
                (ax, top + 4.0 + author_h),
                FONT,
                TEXT,
                Some(wrap_w),
            );
        }
        r.set_clip(None);

        // Composer-Hintergrund
        r.fill_rect(
            Rect::new(content_x, list_bottom, vw - content_x, COMPOSER_H),
            COMPOSER_BAR,
        );

        // Interaktive Widgets
        let mut open: Option<ChannelId> = None;
        let submitted = {
            let mut ui = Ui::new(r, input, &mut self.ui_state);
            ui.rail_button(0, Rect::new(10.0, 12.0, 44.0, 44.0), "M", true);
            ui.rail_button(9000, Rect::new(10.0, 66.0, 44.0, 44.0), "+", false);

            for (idx, ch) in self.channels.iter().enumerate() {
                let rect = Rect::new(
                    RAIL_W + 6.0,
                    HEADER_H + 8.0 + idx as f32 * 32.0,
                    CHAN_W - 12.0,
                    30.0,
                );
                let selected = self.current == Some(ch.id);
                if ui.list_item(1000 + idx as u64, rect, &format!("# {}", ch.name), selected) {
                    open = Some(ch.id);
                }
            }

            let cr = Rect::new(
                content_x + 12.0,
                list_bottom + 10.0,
                vw - content_x - 24.0,
                COMPOSER_H - 20.0,
            );
            let placeholder = format!("Nachricht an #{channel_name} …");
            ui.text_input(COMPOSER_ID, cr, &mut self.composer, &placeholder)
        };

        if let Some(id) = open {
            if self.current != Some(id) {
                self.open_channel(id);
                self.ui_state.focus(COMPOSER_ID);
            }
        }
        if submitted && !self.composer.is_empty() {
            if let Some(cid) = self.current {
                let body = self.composer.take();
                self.core.dispatch(Command::SendMessage {
                    channel_id: cid,
                    body,
                });
            }
        }

        // FPS-Overlay (klein)
        let fps = if input.dt > 0.0 { 1.0 / input.dt } else { 0.0 };
        self.fps_ema = if self.fps_ema == 0.0 {
            fps
        } else {
            self.fps_ema * 0.9 + fps * 0.1
        };
        r.draw_text(
            &format!("{:.0} fps · {} msgs", self.fps_ema, n),
            (content_x + PAD_X, vh - COMPOSER_H - 16.0),
            FONT - 4.0,
            MUTED,
            None,
        );
    }
}

impl App for DesktopApp {
    fn frame(&mut self, input: &FrameInput, r: &mut dyn Renderer) -> bool {
        self.apply_events();
        match self.screen {
            Screen::Login => self.login_frame(input, r),
            Screen::Chat => self.chat_frame(input, r),
        }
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

    tracing::info!("modo desktop (M4) startet");

    let mut app = DesktopApp::new();
    if let Err(err) = modo_client_ui::run("modo", 1180, 820, &mut app) {
        tracing::error!(%err, "client beendet mit fehler");
        std::process::exit(1);
    }
}
