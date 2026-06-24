//! Anwendungs-Trait und Pro-Frame-Eingaben.

use crate::render::Renderer;

/// Editier-/Navigationstasten (nicht-Text), die das UI-Toolkit auswertet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    /// Leertaste — Aktivierungstaste für fokussierte Nicht-Text-Widgets
    /// (z. B. Checkboxen). Textfelder ignorieren sie und nutzen den Text `" "`.
    Space,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Tab,
    Escape,
    /// Alles markieren (Strg+A) — für den mehrzeiligen Composer.
    SelectAll,
}

/// Ein Tastendruck samt Modifikatoren.
#[derive(Debug, Clone, Copy)]
pub struct KeyPress {
    pub key: Key,
    pub shift: bool,
    pub ctrl: bool,
}

/// Eingaben, die der Fenster-Loop pro Frame an die App weiterreicht.
#[derive(Debug, Default, Clone)]
pub struct FrameInput {
    /// Sekunden seit dem letzten Frame.
    pub dt: f32,
    /// Aufsummiertes vertikales Mausrad-Scrollen dieses Frames (Notches,
    /// positiv = nach oben).
    pub scroll_y: f32,
    /// Sichtbereich (logische px).
    pub viewport: (u32, u32),
    /// Reine CPU-Arbeitszeit des vorherigen Frames in Millisekunden
    /// (ohne FPS-Cap-Wartezeit) — der eigentliche Performance-Indikator.
    pub cpu_ms: f32,
    /// Mausposition in logischen Pixeln.
    pub mouse: (f32, f32),
    /// Linke Maustaste aktuell gedrückt.
    pub mouse_down: bool,
    /// Linke Maustaste in diesem Frame heruntergedrückt (Flanke).
    pub mouse_pressed: bool,
    /// Linke Maustaste in diesem Frame losgelassen (Flanke).
    pub mouse_released: bool,
    /// In diesem Frame committeter Text (aus SDL-TextInput/IME).
    pub text: String,
    /// In diesem Frame gedrückte Editier-/Navigationstasten.
    pub keys: Vec<KeyPress>,
    /// Einzufügender Clipboard-Inhalt (Strg+V) dieses Frames.
    pub paste: Option<String>,
}

/// Eine UI-Anwendung, die der Fenster-Loop antreibt.
pub trait App {
    /// Wird einmal pro Frame aufgerufen. Zeichnet über den [`Renderer`].
    /// Rückgabe `false` beendet die Anwendung.
    fn frame(&mut self, input: &FrameInput, renderer: &mut dyn Renderer) -> bool;
}
