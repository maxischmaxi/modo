//! Zentrale Design-Tokens — das „CSS-Variablen"-System der UI.
//!
//! Alle UI-Farben werden aus **einem** [`Tokens`]-Satz abgeleitet; das Umschalten
//! von Hell/Dunkel ([`Mode`]) oder Farbschema ([`Scheme`]) tauscht nur diesen Satz
//! aus. Die Tokens leben zur Laufzeit im Renderer-Backend (siehe
//! [`crate::render::Renderer::tokens`]); jede Zeichenstelle liest sie von dort,
//! statt eigene Konstanten zu halten. [`Typography`] kapselt Schriftfamilie und
//! eine Basisgröße, von der alle weiteren Textgrößen abgeleitet werden.

use cosmic_text::Family;

use crate::geometry::{Color, Fill};

/// Vom Nutzer gewählter Farbmodus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    /// Folgt dem Betriebssystem (siehe [`crate::render::Renderer::system_prefers_dark`]).
    System,
}

/// Aufgelöster Modus (nach Anwenden der OS-Erkennung) — nur noch Hell/Dunkel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveMode {
    Light,
    Dark,
}

/// Farbschema (Akzent-Identität). Einige Schemata sind Verläufe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// Klassisches modo-Blau (Default, solide).
    Midnight,
    /// Ruhiges Schiefergrau (solide).
    Slate,
    /// Kühles Frost-Cyan (solide).
    Nord,
    /// Warmes Pink (solide).
    Rose,
    /// Violett → Cyan (Verlauf).
    Aurora,
    /// Koralle → Amber (Verlauf).
    Sunset,
    /// Smaragd → Lindgrün (Verlauf).
    Forest,
}

/// Wählbare Schriftfamilie. Bewusst nur **System-/generische** Familien (kein
/// Font-Embedding) — generische lösen immer auf, benannte fallen bei Fehlen
/// automatisch auf die Standard-Familie zurück.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    /// System-Standard (Sans-Serif des Betriebssystems).
    System,
    Sans,
    Serif,
    Mono,
    /// „DejaVu Sans" (auf den meisten Linux-Systemen vorhanden).
    DejaVu,
    /// „Noto Sans" (verbreitet, gute Sprachabdeckung).
    Noto,
}

impl FontChoice {
    /// Die cosmic-text-Familie. Für benannte Familien `Family::Name`; ist sie
    /// nicht installiert, fällt cosmic-text automatisch auf die Default-Familie
    /// zurück.
    #[must_use]
    pub fn family(self) -> Family<'static> {
        match self {
            FontChoice::System | FontChoice::Sans => Family::SansSerif,
            FontChoice::Serif => Family::Serif,
            FontChoice::Mono => Family::Monospace,
            FontChoice::DejaVu => Family::Name("DejaVu Sans"),
            FontChoice::Noto => Family::Name("Noto Sans"),
        }
    }

    /// Anzeigename (Settings-UI).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            FontChoice::System => "System-Standard",
            FontChoice::Sans => "Sans-Serif",
            FontChoice::Serif => "Serif",
            FontChoice::Mono => "Monospace",
            FontChoice::DejaVu => "DejaVu Sans",
            FontChoice::Noto => "Noto Sans",
        }
    }

    /// Stabiler Persistenz-Schlüssel.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FontChoice::System => "system",
            FontChoice::Sans => "sans",
            FontChoice::Serif => "serif",
            FontChoice::Mono => "mono",
            FontChoice::DejaVu => "dejavu",
            FontChoice::Noto => "noto",
        }
    }

    #[must_use]
    pub fn from_key(s: &str) -> Option<Self> {
        Some(match s {
            "system" => FontChoice::System,
            "sans" => FontChoice::Sans,
            "serif" => FontChoice::Serif,
            "mono" => FontChoice::Mono,
            "dejavu" => FontChoice::DejaVu,
            "noto" => FontChoice::Noto,
            _ => return None,
        })
    }

    /// Alle Auswahlmöglichkeiten in Anzeige-Reihenfolge.
    pub const ALL: [FontChoice; 6] = [
        FontChoice::System,
        FontChoice::Sans,
        FontChoice::Serif,
        FontChoice::Mono,
        FontChoice::DejaVu,
        FontChoice::Noto,
    ];
}

impl Scheme {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Scheme::Midnight => "Mitternacht",
            Scheme::Slate => "Schiefer",
            Scheme::Nord => "Nord",
            Scheme::Rose => "Rosé",
            Scheme::Aurora => "Aurora (Verlauf)",
            Scheme::Sunset => "Sonnenuntergang (Verlauf)",
            Scheme::Forest => "Wald (Verlauf)",
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Midnight => "midnight",
            Scheme::Slate => "slate",
            Scheme::Nord => "nord",
            Scheme::Rose => "rose",
            Scheme::Aurora => "aurora",
            Scheme::Sunset => "sunset",
            Scheme::Forest => "forest",
        }
    }

    #[must_use]
    pub fn from_key(s: &str) -> Option<Self> {
        Some(match s {
            "midnight" => Scheme::Midnight,
            "slate" => Scheme::Slate,
            "nord" => Scheme::Nord,
            "rose" => Scheme::Rose,
            "aurora" => Scheme::Aurora,
            "sunset" => Scheme::Sunset,
            "forest" => Scheme::Forest,
            _ => return None,
        })
    }

    pub const ALL: [Scheme; 7] = [
        Scheme::Midnight,
        Scheme::Slate,
        Scheme::Nord,
        Scheme::Rose,
        Scheme::Aurora,
        Scheme::Sunset,
        Scheme::Forest,
    ];
}

impl Mode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Mode::Light => "Hell",
            Mode::Dark => "Dunkel",
            Mode::System => "System",
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Light => "light",
            Mode::Dark => "dark",
            Mode::System => "system",
        }
    }

    #[must_use]
    pub fn from_key(s: &str) -> Option<Self> {
        Some(match s {
            "light" => Mode::Light,
            "dark" => Mode::Dark,
            "system" => Mode::System,
            _ => return None,
        })
    }

    pub const ALL: [Mode; 3] = [Mode::Light, Mode::Dark, Mode::System];
}

/// Schriftfamilie + Basisgröße, aus der alle Textgrößen abgeleitet werden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Typography {
    pub family: FontChoice,
    /// Basis-(Body-)Größe in logischen px (z. B. 13/15/17/19).
    pub base: f32,
}

impl Typography {
    /// Größen-Presets für die Settings-UI: (Label, Basisgröße).
    pub const PRESETS: [(&'static str, f32); 4] =
        [("Klein", 13.0), ("Standard", 15.0), ("Groß", 17.0), ("Sehr groß", 19.0)];

    #[must_use]
    pub fn body(&self) -> f32 {
        self.base
    }
    #[must_use]
    pub fn small(&self) -> f32 {
        self.base - 1.0
    }
    #[must_use]
    pub fn tiny(&self) -> f32 {
        self.base - 2.0
    }
    #[must_use]
    pub fn micro(&self) -> f32 {
        (self.base - 4.0).max(9.0)
    }
    /// Channel-/Composer-Kopfzeile.
    #[must_use]
    pub fn header(&self) -> f32 {
        self.base + 1.0
    }
    /// Dialog-Titel.
    #[must_use]
    pub fn dialog_title(&self) -> f32 {
        self.base + 5.0
    }
    /// Dialog-Statuszeile.
    #[must_use]
    pub fn dialog_status(&self) -> f32 {
        self.base - 1.0
    }
    /// Große Screen-Überschrift („modo").
    #[must_use]
    pub fn h_screen(&self) -> f32 {
        self.base + 13.0
    }
    /// Setup-Überschrift.
    #[must_use]
    pub fn h_setup(&self) -> f32 {
        self.base + 11.0
    }
    /// Login-Überschrift.
    #[must_use]
    pub fn h_login(&self) -> f32 {
        self.base + 9.0
    }
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            family: FontChoice::System,
            base: 15.0,
        }
    }
}

/// Gesamte vom Nutzer wählbare Erscheinungsbild-Konfiguration (persistiert).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appearance {
    pub scheme: Scheme,
    pub mode: Mode,
    pub typo: Typography,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            scheme: Scheme::Midnight,
            mode: Mode::Dark,
            typo: Typography::default(),
        }
    }
}

/// Semantischer Token-Satz — die Single Source of Truth aller UI-Farben.
///
/// Benannt nach **Funktion**, nicht nach Aussehen. `Copy`, damit eine
/// Zeichenstelle die Tokens einmal kopieren (`let tk = *r.tokens();`) und dann
/// ohne Borrow-Konflikt mit dem `&mut Renderer` weiterzeichnen kann.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    // -- Flächen / Hintergründe --
    pub bg_app: Color,
    pub bg_rail: Color,
    pub bg_sidebar: Color,
    pub bg_header: Color,
    pub bg_panel: Color,
    pub overlay_backdrop: Color,
    // -- Widget-Flächen (für die ui::Theme-Projektion) --
    pub bg_button: Color,
    pub bg_button_hover: Color,
    pub bg_button_active: Color,
    pub bg_input: Color,
    pub bg_input_focused: Color,
    pub item_hover: Color,
    pub item_selected: Color,
    // -- Linien --
    pub border: Color,
    pub divider: Color,
    pub focus_ring: Color,
    // -- Text --
    pub text: Color,
    pub text_muted: Color,
    pub text_title: Color,
    pub text_on_accent: Color,
    pub text_author: Color,
    pub text_mine: Color,
    pub text_error: Color,
    // -- Rich-Text --
    pub link: Color,
    pub code_text: Color,
    pub code_bg: Color,
    /// Rahmen um Code-Blöcke (dezente Abgrenzung gegen den Nachrichten-Hintergrund).
    pub code_border: Color,
    pub inline_code_bg: Color,
    pub quote_bar: Color,
    // -- Akzent (dürfen Verlauf sein) --
    pub accent: Fill,
    pub accent_hover: Fill,
    pub accent_active: Fill,
    // -- abgeleitet, solide --
    pub selection: Color,
    // -- Status (akzent-unabhängig) --
    /// Grün für aktive Calls / Online-Indikatoren (pulsierendes Sidebar-Icon).
    pub status_active: Color,
}

/// Neutrale (akzent-unabhängige) Basispalette eines Modus.
struct Neutral {
    bg_app: Color,
    bg_rail: Color,
    bg_sidebar: Color,
    bg_header: Color,
    bg_panel: Color,
    overlay_backdrop: Color,
    bg_button: Color,
    bg_button_hover: Color,
    bg_button_active: Color,
    bg_input: Color,
    bg_input_focused: Color,
    item_hover: Color,
    border: Color,
    divider: Color,
    text: Color,
    text_muted: Color,
    text_title: Color,
    text_mine: Color,
    text_error: Color,
    code_text: Color,
    code_bg: Color,
    code_border: Color,
    inline_code_bg: Color,
    quote_bar: Color,
    status_active: Color,
}

/// Akzent-Beschreibung eines Schemas in einem Modus.
struct Accent {
    fill: Fill,
    hover: Fill,
    active: Fill,
    /// Lesbare Textfarbe **auf** der Akzentfläche.
    on: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r, g, b)
}

fn dark_neutral() -> Neutral {
    Neutral {
        bg_app: rgb(18, 20, 26),
        bg_rail: rgb(28, 31, 38),
        bg_sidebar: rgb(33, 36, 44),
        bg_header: rgb(24, 27, 34),
        bg_panel: rgb(36, 40, 49),
        overlay_backdrop: Color::rgba(0, 0, 0, 150),
        bg_button: rgb(46, 50, 60),
        bg_button_hover: rgb(60, 65, 78),
        bg_button_active: rgb(72, 80, 96),
        bg_input: rgb(40, 44, 53),
        bg_input_focused: rgb(48, 53, 64),
        item_hover: Color::rgba(255, 255, 255, 18),
        border: rgb(58, 64, 78),
        divider: rgb(44, 48, 58),
        text: rgb(220, 223, 228),
        text_muted: rgb(140, 145, 155),
        text_title: rgb(226, 229, 234),
        text_mine: rgb(150, 230, 170),
        text_error: rgb(240, 130, 130),
        code_text: rgb(226, 200, 160),
        code_bg: rgb(28, 31, 39),
        code_border: rgb(50, 55, 68),
        inline_code_bg: rgb(46, 50, 60),
        quote_bar: rgb(90, 98, 116),
        status_active: rgb(80, 210, 120),
    }
}

fn light_neutral() -> Neutral {
    Neutral {
        bg_app: rgb(248, 249, 251),
        bg_rail: rgb(232, 234, 239),
        bg_sidebar: rgb(240, 241, 245),
        bg_header: rgb(255, 255, 255),
        bg_panel: rgb(255, 255, 255),
        overlay_backdrop: Color::rgba(0, 0, 0, 90),
        bg_button: rgb(232, 234, 239),
        bg_button_hover: rgb(222, 225, 232),
        bg_button_active: rgb(210, 214, 223),
        bg_input: rgb(238, 240, 244),
        bg_input_focused: rgb(230, 233, 239),
        item_hover: Color::rgba(0, 0, 0, 14),
        border: rgb(214, 218, 226),
        divider: rgb(224, 227, 233),
        text: rgb(28, 32, 40),
        text_muted: rgb(110, 116, 128),
        text_title: rgb(22, 26, 33),
        text_mine: rgb(40, 150, 90),
        text_error: rgb(200, 60, 60),
        code_text: rgb(120, 92, 40),
        code_bg: rgb(238, 240, 244),
        code_border: rgb(220, 223, 230),
        inline_code_bg: rgb(228, 231, 237),
        quote_bar: rgb(170, 176, 188),
        status_active: rgb(40, 170, 90),
    }
}

/// Baut eine solide Akzent-Beschreibung aus einer Grundfarbe (hover heller,
/// active dunkler).
fn solid_accent(base: Color, on: Color) -> Accent {
    Accent {
        fill: Fill::Solid(base),
        hover: Fill::Solid(base.shade(0.08)),
        active: Fill::Solid(base.shade(-0.08)),
        on,
    }
}

/// Baut eine Verlaufs-Akzent-Beschreibung (hover heller, active dunkler).
fn gradient_accent(a: Color, b: Color, angle: f32, on: Color) -> Accent {
    let shift = |amount: f32| Fill::Linear {
        a: a.shade(amount),
        b: b.shade(amount),
        angle_deg: angle,
    };
    Accent {
        fill: Fill::Linear { a, b, angle_deg: angle },
        hover: shift(0.08),
        active: shift(-0.08),
        on,
    }
}

fn accent_for(scheme: Scheme, mode: EffectiveMode) -> Accent {
    let dark = mode == EffectiveMode::Dark;
    match scheme {
        Scheme::Midnight => {
            let base = if dark { rgb(120, 170, 255) } else { rgb(48, 120, 230) };
            solid_accent(base, rgb(248, 250, 255))
        }
        Scheme::Slate => {
            let base = if dark { rgb(120, 132, 154) } else { rgb(88, 100, 122) };
            solid_accent(base, rgb(248, 250, 252))
        }
        Scheme::Nord => {
            let base = if dark { rgb(136, 192, 208) } else { rgb(94, 158, 178) };
            // Helles Cyan → dunkle Schrift darauf.
            solid_accent(base, rgb(26, 34, 44))
        }
        Scheme::Rose => {
            let base = if dark { rgb(236, 112, 160) } else { rgb(210, 72, 128) };
            solid_accent(base, rgb(255, 250, 252))
        }
        Scheme::Aurora => gradient_accent(rgb(124, 77, 255), rgb(0, 200, 255), 115.0, rgb(250, 250, 255)),
        Scheme::Sunset => {
            // Hell/warm → dunkle Schrift darauf.
            gradient_accent(rgb(255, 94, 98), rgb(255, 175, 89), 120.0, rgb(40, 24, 20))
        }
        Scheme::Forest => gradient_accent(rgb(34, 160, 94), rgb(90, 200, 120), 110.0, rgb(245, 250, 246)),
    }
}

/// Leitet den vollständigen Token-Satz aus Schema + (aufgelöstem) Modus ab.
#[must_use]
pub fn build_tokens(scheme: Scheme, mode: EffectiveMode) -> Tokens {
    let n = match mode {
        EffectiveMode::Dark => dark_neutral(),
        EffectiveMode::Light => light_neutral(),
    };
    let a = accent_for(scheme, mode);
    let accent_base = a.fill.base();
    let dark = mode == EffectiveMode::Dark;

    // Abgeleitete Töne.
    let link = if dark {
        accent_base.shade(0.12)
    } else {
        accent_base.shade(-0.12)
    };
    let text_author = if dark {
        accent_base.shade(0.10)
    } else {
        accent_base.shade(-0.18)
    };
    // Auswahl-Hintergrund: dezent akzent-getönt über der Sidebar-Fläche (solide,
    // damit helle Schrift sicher lesbar bleibt).
    let item_selected = Color::lerp(n.bg_sidebar, accent_base, if dark { 0.22 } else { 0.18 });

    Tokens {
        bg_app: n.bg_app,
        bg_rail: n.bg_rail,
        bg_sidebar: n.bg_sidebar,
        bg_header: n.bg_header,
        bg_panel: n.bg_panel,
        overlay_backdrop: n.overlay_backdrop,
        bg_button: n.bg_button,
        bg_button_hover: n.bg_button_hover,
        bg_button_active: n.bg_button_active,
        bg_input: n.bg_input,
        bg_input_focused: n.bg_input_focused,
        item_hover: n.item_hover,
        item_selected,
        border: n.border,
        divider: n.divider,
        focus_ring: accent_base,
        text: n.text,
        text_muted: n.text_muted,
        text_title: n.text_title,
        text_on_accent: a.on,
        text_author,
        text_mine: n.text_mine,
        text_error: n.text_error,
        link,
        code_text: n.code_text,
        code_bg: n.code_bg,
        code_border: n.code_border,
        inline_code_bg: n.inline_code_bg,
        quote_bar: n.quote_bar,
        accent: a.fill,
        accent_hover: a.hover,
        accent_active: a.active,
        selection: Color { a: 70, ..accent_base },
        status_active: n.status_active,
    }
}

impl Default for Tokens {
    /// Dunkles Standardschema (Midnight) — Startwert, bis die Appearance
    /// angewendet ist.
    fn default() -> Self {
        build_tokens(Scheme::Midnight, EffectiveMode::Dark)
    }
}
