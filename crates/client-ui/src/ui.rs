//! Minimales Immediate-Mode-UI-Toolkit auf Basis des [`Renderer`]-Traits.
//!
//! Interaktive Widgets folgen dem klassischen Immediate-Mode-Muster mit
//! `hot`/`active`-IDs: `active` (gedrückt gehaltenes Widget) wird über Frames
//! hinweg in [`UiState`] gehalten, das die App besitzt. Ein Klick gilt erst,
//! wenn die Maustaste **über** demselben Widget losgelassen wird.
//!
//! Texteingabe mit IME/Auswahl ist bewusst noch nicht Teil dieses Kerns
//! (kommt in M3); M2 liefert Maus-Interaktion (Buttons, Listeneinträge).

use crate::app::{FrameInput, Key};
use crate::geometry::{Color, Rect};
use crate::render::Renderer;

/// Eindeutige, vom Aufrufer vergebene Widget-ID innerhalb eines Frames.
pub type Id = u64;

/// Persistenter UI-Zustand über Frames hinweg (von der App gehalten).
#[derive(Default)]
pub struct UiState {
    active: Option<Id>,
    focused: Option<Id>,
    blink: u32,
}

impl UiState {
    /// Fokus explizit setzen (z. B. um den Composer beim Start zu fokussieren).
    pub fn focus(&mut self, id: Id) {
        self.focused = Some(id);
    }

    /// Aktuell fokussiertes Widget (für Tab-Navigation).
    #[must_use]
    pub fn focused(&self) -> Option<Id> {
        self.focused
    }
}

/// Farb-/Größen-Theme der Widgets.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub button: Color,
    pub button_hover: Color,
    pub button_active: Color,
    pub item_hover: Color,
    pub item_selected: Color,
    pub input_bg: Color,
    pub input_bg_focused: Color,
    pub text: Color,
    pub text_muted: Color,
    pub font_size: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            button: Color::rgb(46, 50, 60),
            button_hover: Color::rgb(60, 65, 78),
            button_active: Color::rgb(72, 80, 96),
            item_hover: Color::rgba(255, 255, 255, 18),
            item_selected: Color::rgb(56, 62, 78),
            input_bg: Color::rgb(40, 44, 53),
            input_bg_focused: Color::rgb(48, 53, 64),
            text: Color::rgb(220, 223, 228),
            text_muted: Color::rgb(140, 145, 155),
            font_size: 15.0,
        }
    }
}

/// Editierbarer einzeiliger Textpuffer mit Caret (Byte-Offset auf Zeichengrenze).
///
/// Mehrzeilige Eingabe (Shift+Enter) ist bewusst noch nicht enthalten — der
/// Composer ist einzeilig; das deckt den IME-/Editier-Kern ab.
#[derive(Default)]
pub struct TextField {
    text: String,
    caret: usize,
    scroll_x: f32,
}

impl TextField {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Erzeugt ein Feld mit vorbelegtem Text (Caret am Ende).
    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let caret = text.len();
        Self {
            text,
            caret,
            scroll_x: 0.0,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Entnimmt den Text und leert das Feld (z. B. nach dem Senden).
    pub fn take(&mut self) -> String {
        self.caret = 0;
        self.scroll_x = 0.0;
        std::mem::take(&mut self.text)
    }

    fn insert_str(&mut self, s: &str) {
        // Steuerzeichen (inkl. Zeilenumbrüche) für die einzeilige Eingabe glätten.
        let cleaned: String = s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        self.text.insert_str(self.caret, &cleaned);
        self.caret += cleaned.len();
    }

    fn backspace(&mut self) {
        if self.caret == 0 {
            return;
        }
        let prev = self.text[..self.caret]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        let start = self.caret - prev;
        self.text.replace_range(start..self.caret, "");
        self.caret = start;
    }

    fn delete(&mut self) {
        if self.caret >= self.text.len() {
            return;
        }
        let next = self.text[self.caret..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        self.text.replace_range(self.caret..self.caret + next, "");
    }

    fn move_left(&mut self) {
        let prev = self.text[..self.caret]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        self.caret -= prev;
    }

    fn move_right(&mut self) {
        if self.caret >= self.text.len() {
            return;
        }
        let next = self.text[self.caret..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        self.caret += next;
    }
}

/// Pro-Frame-Kontext, der den Renderer, die Eingaben und den persistenten
/// Zustand bündelt.
pub struct Ui<'a> {
    r: &'a mut dyn Renderer,
    input: &'a FrameInput,
    state: &'a mut UiState,
    theme: Theme,
}

impl<'a> Ui<'a> {
    pub fn new(r: &'a mut dyn Renderer, input: &'a FrameInput, state: &'a mut UiState) -> Self {
        state.blink = state.blink.wrapping_add(1);
        Self {
            r,
            input,
            state,
            theme: Theme::default(),
        }
    }

    #[must_use]
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Direktzugriff auf den Renderer für eigenes Zeichnen.
    pub fn renderer(&mut self) -> &mut dyn Renderer {
        self.r
    }

    #[must_use]
    pub fn input(&self) -> &FrameInput {
        self.input
    }

    fn hovered(&self, rect: Rect) -> bool {
        rect.contains(self.input.mouse.0, self.input.mouse.1)
    }

    /// Gemeinsame Klick-Logik: liefert `(hover, clicked)`.
    fn interact(&mut self, id: Id, rect: Rect) -> (bool, bool) {
        let hover = self.hovered(rect);
        let mut clicked = false;
        if self.state.active == Some(id) {
            if self.input.mouse_released {
                if hover {
                    clicked = true;
                }
                self.state.active = None;
            }
        } else if self.state.active.is_none() && hover && self.input.mouse_pressed {
            self.state.active = Some(id);
        }
        (hover, clicked)
    }

    // --- nicht-interaktive Primitiven ---

    pub fn panel(&mut self, rect: Rect, color: Color) {
        self.r.fill_rect(rect, color);
    }

    pub fn label(&mut self, pos: (f32, f32), text: &str, color: Color) {
        self.r
            .draw_text(text, pos, self.theme.font_size, color, None);
    }

    pub fn label_sized(&mut self, pos: (f32, f32), text: &str, size: f32, color: Color) {
        self.r.draw_text(text, pos, size, color, None);
    }

    fn draw_centered(&mut self, rect: Rect, text: &str, color: Color) {
        let (tw, th) = self.r.measure_text(text, self.theme.font_size, None);
        let pos = (rect.x + (rect.w - tw) * 0.5, rect.y + (rect.h - th) * 0.5);
        self.r
            .draw_text(text, pos, self.theme.font_size, color, None);
    }

    fn draw_left(&mut self, rect: Rect, text: &str, pad_x: f32, color: Color) {
        let (_, th) = self.r.measure_text(text, self.theme.font_size, None);
        let pos = (rect.x + pad_x, rect.y + (rect.h - th) * 0.5);
        self.r
            .draw_text(text, pos, self.theme.font_size, color, None);
    }

    // --- interaktive Widgets ---

    /// Klassischer Button. Gibt `true` zurück, wenn in diesem Frame geklickt.
    pub fn button(&mut self, id: Id, rect: Rect, label: &str) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        let bg = if self.state.active == Some(id) && hover {
            self.theme.button_active
        } else if hover {
            self.theme.button_hover
        } else {
            self.theme.button
        };
        self.r.fill_rect(rect, bg);
        let text = self.theme.text;
        self.draw_centered(rect, label, text);
        clicked
    }

    /// Listeneintrag (z. B. Channel-Zeile), links ausgerichtet, mit Auswahl-
    /// und Hover-Hervorhebung. Gibt `true` bei Klick zurück.
    pub fn list_item(&mut self, id: Id, rect: Rect, label: &str, selected: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        if selected {
            self.r.fill_rect(rect, self.theme.item_selected);
        } else if hover {
            self.r.fill_rect(rect, self.theme.item_hover);
        }
        let color = if selected {
            self.theme.text
        } else {
            self.theme.text_muted
        };
        self.draw_left(rect, label, 12.0, color);
        clicked
    }

    /// Runder/quadratischer Icon-Button für die Server-Leiste; zeigt ein
    /// Initial-Zeichen. Gibt `true` bei Klick zurück.
    pub fn rail_button(&mut self, id: Id, rect: Rect, initial: &str, selected: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        let bg = if selected {
            self.theme.button_active
        } else if hover {
            self.theme.button_hover
        } else {
            self.theme.button
        };
        self.r.fill_rect(rect, bg);
        let text = self.theme.text;
        self.draw_centered(rect, initial, text);
        clicked
    }

    /// Einzeiliges Texteingabefeld. Gibt `true` zurück, wenn in diesem Frame
    /// Enter gedrückt (gesendet) wurde. `field` hält Text + Caret über Frames.
    pub fn text_input(
        &mut self,
        id: Id,
        rect: Rect,
        field: &mut TextField,
        placeholder: &str,
    ) -> bool {
        self.input_impl(id, rect, field, placeholder, false)
    }

    /// Wie [`Ui::text_input`], stellt den Inhalt aber maskiert (`•`) dar.
    pub fn password_input(
        &mut self,
        id: Id,
        rect: Rect,
        field: &mut TextField,
        placeholder: &str,
    ) -> bool {
        self.input_impl(id, rect, field, placeholder, true)
    }

    fn input_impl(
        &mut self,
        id: Id,
        rect: Rect,
        field: &mut TextField,
        placeholder: &str,
        mask: bool,
    ) -> bool {
        let hover = self.hovered(rect);
        if self.input.mouse_pressed {
            if hover {
                self.state.focused = Some(id);
            } else if self.state.focused == Some(id) {
                self.state.focused = None;
            }
        }
        let focused = self.state.focused == Some(id);
        let mut submitted = false;

        if focused {
            if let Some(paste) = &self.input.paste {
                field.insert_str(paste);
            }
            if !self.input.text.is_empty() {
                field.insert_str(&self.input.text);
            }
            for kp in &self.input.keys {
                match kp.key {
                    Key::Enter => submitted = true,
                    Key::Backspace => field.backspace(),
                    Key::Delete => field.delete(),
                    Key::Left => field.move_left(),
                    Key::Right => field.move_right(),
                    Key::Home => field.caret = 0,
                    Key::End => field.caret = field.text.len(),
                    Key::Escape => self.state.focused = None,
                    _ => {}
                }
            }
        }

        // Anzeige-Strings (maskiert oder Klartext).
        let display = if mask {
            "•".repeat(field.text.chars().count())
        } else {
            field.text.clone()
        };
        let caret_prefix = if field.caret == 0 {
            String::new()
        } else if mask {
            "•".repeat(field.text[..field.caret].chars().count())
        } else {
            field.text[..field.caret].to_string()
        };

        let bg = if focused {
            self.theme.input_bg_focused
        } else {
            self.theme.input_bg
        };
        self.r.fill_rect(rect, bg);

        let pad = 10.0;
        let inner = Rect::new(rect.x + pad, rect.y, (rect.w - pad * 2.0).max(0.0), rect.h);
        let fsize = self.theme.font_size;
        let (_, th) = self.r.measure_text("Ag", fsize, None);
        let ty = rect.y + (rect.h - th) * 0.5;

        let caret_w = if caret_prefix.is_empty() {
            0.0
        } else {
            self.r.measure_text(&caret_prefix, fsize, None).0
        };
        if caret_w - field.scroll_x > inner.w {
            field.scroll_x = caret_w - inner.w;
        }
        if caret_w - field.scroll_x < 0.0 {
            field.scroll_x = caret_w;
        }
        field.scroll_x = field.scroll_x.max(0.0);

        self.r.set_clip(Some(inner));
        if display.is_empty() && !focused {
            self.r.draw_text(
                placeholder,
                (inner.x, ty),
                fsize,
                self.theme.text_muted,
                None,
            );
        } else if !display.is_empty() {
            let text_color = self.theme.text;
            self.r.draw_text(
                &display,
                (inner.x - field.scroll_x, ty),
                fsize,
                text_color,
                None,
            );
        }
        if focused && (self.state.blink / 30).is_multiple_of(2) {
            let cx = inner.x + caret_w - field.scroll_x;
            let caret_color = self.theme.text;
            self.r.fill_rect(
                Rect::new(cx, rect.y + (rect.h - th) * 0.5, 2.0, th),
                caret_color,
            );
        }
        self.r.set_clip(None);

        submitted
    }
}
