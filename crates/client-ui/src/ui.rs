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
use crate::geometry::{Color, Fill, Rect};
use crate::icons::Icon;
use crate::render::Renderer;
use crate::theme::{Tokens, Typography};

/// Eindeutige, vom Aufrufer vergebene Widget-ID innerhalb eines Frames.
pub type Id = u64;

/// Dauer einer Caret-Halbphase (sichtbar bzw. unsichtbar) in Sekunden.
/// Eine volle Blink-Periode ist das Doppelte → ruhiges ~0,8-Hz-Blinken,
/// unabhängig von der Framerate.
const CARET_BLINK_SECS: f32 = 0.6;

/// Breite einer Einrück-Ebene in Leerzeichen (Tab-Stopp-Raster des Composers).
/// Tab fügt im Code praktisch vier Leerzeichen ein; das hält [`Composer::insert_str`]
/// (Tab→Leerzeichen) und die Tab-/Shift+Tab-Einrückung in einer Quelle synchron.
const TAB_WIDTH: usize = 4;

/// Modaler Dialog — Geometrie (Farben/Größen kommen aus den Tokens/der Typografie).
/// Eckenradius des Panels.
const DIALOG_RADIUS: f32 = 10.0;
/// Innenabstand links/rechts des Panels.
const DIALOG_PAD: f32 = 24.0;
/// Höhe der Titelzeile (Titel + Schließen-Button).
const DIALOG_TITLE_H: f32 = 50.0;
/// Höhe der Statuszeile am unteren Rand (0, wenn kein Status gesetzt ist).
const DIALOG_STATUS_H: f32 = 36.0;

/// Verzögerung, bis ein Hover-Tooltip erscheint (Sekunden).
const TOOLTIP_DELAY: f32 = 0.5;

/// Persistenter UI-Zustand über Frames hinweg (von der App gehalten).
#[derive(Default)]
pub struct UiState {
    active: Option<Id>,
    focused: Option<Id>,
    /// Zeitakkumulator für das Caret-Blinken (Sekunden, frameratenunabhängig).
    blink_secs: f32,
    /// Zuletzt per [`Ui::interact`] behandeltes Widget (für [`Ui::tooltip`]).
    last_id: Option<Id>,
    last_rect: Rect,
    last_hover: bool,
    /// In diesem Frame angemeldeter Tooltip (Widget-ID, Ankerrechteck, Text).
    tip_candidate: Option<(Id, Rect, String)>,
    /// Widget, über dem aktuell verweilt wird, + Verweildauer (für die Verzögerung).
    tip_id: Option<Id>,
    tip_secs: f32,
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

/// Ergebnis eines [`Ui::drag_handle`]-Aufrufs für einen vertikalen Zieh-Griff.
#[derive(Debug, Clone, Copy, Default)]
pub struct DragState {
    /// Maus schwebt über dem Griff (für die Cursor-Form, auch ohne Ziehen).
    pub hovering: bool,
    /// Wird in diesem Frame aktiv gezogen (gedrückt gehalten).
    pub dragging: bool,
    /// Wurde in diesem Frame losgelassen (Endpunkt → z. B. Persistenz auslösen).
    pub released: bool,
    /// Aktuelle Maus-X-Position in logischen Pixeln (zum Berechnen der Breite).
    pub mouse_x: f32,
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

/// Rückgabe von [`Ui::composer`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ComposerAction {
    /// Enter (ohne Shift) wurde gedrückt → Nachricht absenden.
    pub submitted: bool,
    /// Der Inhalt hat sich in diesem Frame geändert.
    pub changed: bool,
}

/// Beschreibung eines modalen Dialogs für [`Ui::dialog`].
///
/// Das Widget zeichnet selbst den abgedunkelten Hintergrund, das zentrierte,
/// abgerundete Panel mit Rahmen, die Titelzeile mit Schließen-Button (✕) und —
/// falls [`Dialog::status`] gesetzt ist — eine Statuszeile am unteren Rand. Den
/// Innenbereich füllt der `body`-Closure (siehe [`Ui::dialog`]).
#[derive(Debug, Clone, Copy)]
pub struct Dialog<'t> {
    /// Titel in der Kopfzeile.
    pub title: &'t str,
    /// Wunschbreite/-höhe (logische px); wird in den Sichtbereich geklemmt.
    pub width: f32,
    pub height: f32,
    /// Statustext am unteren Rand (leer = keine Statuszeile).
    pub status: &'t str,
    /// Färbt den Statustext als Fehler ein.
    pub status_error: bool,
    /// Klick auf den abgedunkelten Hintergrund schließt den Dialog.
    pub dismiss_on_backdrop: bool,
}

impl Default for Dialog<'_> {
    fn default() -> Self {
        Self {
            title: "",
            width: 460.0,
            height: 380.0,
            status: "",
            status_error: false,
            dismiss_on_backdrop: true,
        }
    }
}

/// Ergebnis von [`Ui::dialog`].
pub struct DialogResponse<R> {
    /// Der Dialog soll geschlossen werden (Klick auf ✕, **Escape** oder Klick
    /// auf den abgedunkelten Hintergrund).
    pub closed: bool,
    /// Rückgabewert des `body`-Closures.
    pub inner: R,
}

/// Mehrzeiliger Rich-Text-**Quell**-Editor (modo-Markup) für den Chat-Composer:
/// Soft-Wrap, Auswahl (Shift+Pfeile/Klick-Ziehen/Strg+A), vertikale Navigation
/// und Paste. Der Inhalt ist Markup-Text — gesendet wird er roh, gerendert wird
/// er in der Timeline (siehe [`crate::richtext`]).
#[derive(Default)]
pub struct Composer {
    text: String,
    caret: usize,
    /// Ankerpunkt einer Auswahl (das andere Ende ist `caret`); `None` = keine Auswahl.
    sel_anchor: Option<usize>,
    scroll_y: f32,
    /// Wunsch-X-Position für Hoch/Runter (in logischen px relativ zum Zeilenanfang).
    pref_x: Option<f32>,
}

impl Composer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// `true`, wenn der Composer (abgesehen von Whitespace) leer ist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Entnimmt den Inhalt und setzt den Composer zurück (z. B. nach dem Senden).
    pub fn take(&mut self) -> String {
        self.caret = 0;
        self.sel_anchor = None;
        self.scroll_y = 0.0;
        self.pref_x = None;
        std::mem::take(&mut self.text)
    }

    fn selection(&self) -> Option<(usize, usize)> {
        self.sel_anchor
            .filter(|&a| a != self.caret)
            .map(|a| (a.min(self.caret), a.max(self.caret)))
    }

    fn delete_selection(&mut self) -> bool {
        if let Some((s, e)) = self.selection() {
            self.text.replace_range(s..e, "");
            self.caret = s;
            self.sel_anchor = None;
            true
        } else {
            self.sel_anchor = None;
            false
        }
    }

    fn set_caret(&mut self, pos: usize, extend: bool) {
        if extend {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.caret);
            }
        } else {
            self.sel_anchor = None;
        }
        self.caret = pos.min(self.text.len());
    }

    /// Fügt Text an der Auswahl/Caret ein (Auswahl wird ersetzt). Behält
    /// Zeilenumbrüche, wandelt Tabs in Leerzeichen, verwirft andere Steuerzeichen.
    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        let mut cleaned = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '\n' => cleaned.push('\n'),
                '\t' => {
                    for _ in 0..TAB_WIDTH {
                        cleaned.push(' ');
                    }
                }
                '\r' => {}
                c if c.is_control() => {}
                c => cleaned.push(c),
            }
        }
        self.text.insert_str(self.caret, &cleaned);
        self.caret += cleaned.len();
        self.pref_x = None;
    }

    fn backspace(&mut self) {
        self.pref_x = None;
        if self.delete_selection() {
            return;
        }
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
        self.pref_x = None;
        if self.delete_selection() {
            return;
        }
        if self.caret >= self.text.len() {
            return;
        }
        let next = self.text[self.caret..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        self.text.replace_range(self.caret..self.caret + next, "");
    }

    fn move_left(&mut self, extend: bool) {
        self.pref_x = None;
        if !extend {
            if let Some((s, _)) = self.selection() {
                self.caret = s;
                self.sel_anchor = None;
                return;
            }
        }
        let prev = self.text[..self.caret]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        self.set_caret(self.caret.saturating_sub(prev), extend);
    }

    fn move_right(&mut self, extend: bool) {
        self.pref_x = None;
        if !extend {
            if let Some((_, e)) = self.selection() {
                self.caret = e;
                self.sel_anchor = None;
                return;
            }
        }
        let next = self.text[self.caret..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        self.set_caret(self.caret + next, extend);
    }

    fn select_all(&mut self) {
        self.sel_anchor = Some(0);
        self.caret = self.text.len();
        self.pref_x = None;
    }

    /// Umschließt die Auswahl (oder den Caret) mit `prefix`/`suffix` — die Basis
    /// der Inline-Toolbar (Fett/Kursiv/Code/Link). Ohne Auswahl steht der Caret
    /// danach zwischen den Markern.
    pub fn wrap_selection(&mut self, prefix: &str, suffix: &str) {
        let (s, e) = self.selection().unwrap_or((self.caret, self.caret));
        self.text.insert_str(e, suffix);
        self.text.insert_str(s, prefix);
        let inner_s = s + prefix.len();
        let inner_e = e + prefix.len();
        if inner_s == inner_e {
            self.caret = inner_s;
            self.sel_anchor = None;
        } else {
            self.sel_anchor = Some(inner_s);
            self.caret = inner_e;
        }
        self.pref_x = None;
    }

    /// Schaltet ein Zeilen-Präfix (`"- "`, `"> "`, `"1. "`) für alle von der
    /// Auswahl berührten Zeilen um (Block-Toolbar: Listen/Zitate).
    pub fn toggle_line_prefix(&mut self, prefix: &str) {
        let (s, e) = self.selection().unwrap_or((self.caret, self.caret));
        let starts = self.touched_line_starts(s, e);
        let first = starts[0];
        let all_have = starts
            .iter()
            .all(|&p| self.text[p..].starts_with(prefix));
        for &p in starts.iter().rev() {
            if all_have {
                self.text.replace_range(p..p + prefix.len(), "");
            } else if !self.text[p..].starts_with(prefix) {
                self.text.insert_str(p, prefix);
            }
        }
        // Auswahl über den (neu vermessenen) Block legen.
        self.select_block(first, starts.len());
    }

    /// Spalte des Caret (Zeichen seit Zeilenanfang). Da [`Self::insert_str`] Tabs
    /// stets zu Leerzeichen wandelt, enthält der Text nie echte Tabs — eine Spalte
    /// entspricht damit genau einem Zeichen.
    fn caret_column(&self) -> usize {
        let ls = line_start(&self.text, self.caret);
        self.text[ls..self.caret].chars().count()
    }

    /// Byte-Offsets aller logischen Zeilenanfänge, die der Bereich `[s, e]`
    /// berührt (mindestens die Zeile von `s`). Endet die Markierung am
    /// Zeilenanfang, zählt diese Folgezeile nicht mehr mit.
    fn touched_line_starts(&self, s: usize, e: usize) -> Vec<usize> {
        let first = line_start(&self.text, s);
        let last = if e > s { e - 1 } else { e };
        let mut starts = vec![first];
        let mut ls = first;
        while let Some(p) = self.text[ls..].find('\n') {
            let nls = ls + p + 1;
            if nls > last {
                break;
            }
            starts.push(nls);
            ls = nls;
        }
        starts
    }

    /// Legt die Auswahl über die `count` logischen Zeilen ab `first` und setzt
    /// den Caret ans Blockende. Nach Ein-/Ausrücken neu vermessen, da sich die
    /// Offsets verschoben haben.
    fn select_block(&mut self, first: usize, count: usize) {
        let mut pos = first;
        for _ in 0..count.saturating_sub(1) {
            pos = self.text[pos..]
                .find('\n')
                .map_or(self.text.len(), |p| pos + p + 1);
        }
        let block_end = self.text[pos..]
            .find('\n')
            .map_or(self.text.len(), |p| pos + p);
        self.sel_anchor = Some(first);
        self.caret = block_end;
        self.pref_x = None;
    }

    /// Entfernt am Zeilenanfang `ls` bis zu eine Tab-Ebene (`TAB_WIDTH`)
    /// führender Leerzeichen und liefert die Anzahl entfernter Zeichen.
    fn strip_indent_at(&mut self, ls: usize) -> usize {
        let n = self.text[ls..]
            .chars()
            .take(TAB_WIDTH)
            .take_while(|&ch| ch == ' ')
            .count();
        if n > 0 {
            self.text.replace_range(ls..ls + n, "");
        }
        n
    }

    /// **Tab**: rückt ein. Eine *mehrzeilige* Auswahl rückt jede berührte Zeile
    /// um eine Ebene ein und bleibt über dem Block bestehen (wiederholtes Tab
    /// rückt weiter ein). Sonst werden am Caret Leerzeichen bis zum nächsten
    /// Tab-Stopp eingefügt — am Zeilenanfang genau `TAB_WIDTH`, sonst weniger,
    /// damit Spalten am 4er-Raster ausgerichtet bleiben. Ein *einzeiliges*
    /// Markieren wird durch die Einrückung ersetzt (wie in Code-Editoren).
    fn indent(&mut self) {
        if let Some((s, e)) = self.selection() {
            if self.text[s..e].contains('\n') {
                let starts = self.touched_line_starts(s, e);
                for &p in starts.iter().rev() {
                    for _ in 0..TAB_WIDTH {
                        self.text.insert(p, ' ');
                    }
                }
                self.select_block(starts[0], starts.len());
                return;
            }
        }
        self.delete_selection();
        let n = TAB_WIDTH - (self.caret_column() % TAB_WIDTH);
        for _ in 0..n {
            self.text.insert(self.caret, ' ');
            self.caret += 1;
        }
        self.pref_x = None;
    }

    /// **Shift+Tab**: rückt aus. Mit Auswahl alle berührten Zeilen (Auswahl bleibt
    /// über dem Block), ohne Auswahl die aktuelle Zeile — jeweils bis zu eine
    /// Tab-Ebene führender Leerzeichen entfernen. Der Caret wandert um die in
    /// seiner Zeile entfernten Zeichen nach links, nie vor den Zeilenanfang.
    fn dedent(&mut self) {
        if let Some((s, e)) = self.selection() {
            let starts = self.touched_line_starts(s, e);
            for &p in starts.iter().rev() {
                self.strip_indent_at(p);
            }
            self.select_block(starts[0], starts.len());
        } else {
            let ls = line_start(&self.text, self.caret);
            let removed = self.strip_indent_at(ls);
            self.caret = self.caret.saturating_sub(removed).max(ls);
            self.sel_anchor = None;
            self.pref_x = None;
        }
    }

    /// Behandelt **Enter** (ohne Shift) kontextabhängig wie ein Rich-Text-Feld:
    /// In einer Liste/einem Zitat wird die Liste fortgeführt (nächster Marker bzw.
    /// hochgezählte Nummer), ein leeres Item verlässt die Liste; in einem
    /// Codeblock wird ein Zeilenumbruch eingefügt. Sonst gibt die Methode `true`
    /// zurück → die Nachricht soll gesendet werden.
    fn handle_enter(&mut self) -> bool {
        self.delete_selection();
        if self.in_code_block() {
            self.insert_str("\n");
            return false;
        }
        let ls = line_start(&self.text, self.caret);
        let le = self.text[ls..]
            .find('\n')
            .map_or(self.text.len(), |p| ls + p);
        let line = self.text[ls..le].to_string();
        if let Some((prefix_len, empty, next_prefix)) = list_continuation(&line) {
            if empty {
                // Leeres Item → Marker entfernen und Liste verlassen.
                self.text.replace_range(ls..ls + prefix_len, "");
                self.caret = ls;
                self.pref_x = None;
            } else {
                self.insert_str(&format!("\n{next_prefix}"));
            }
            return false;
        }
        true
    }

    /// `true`, wenn der Caret innerhalb eines (noch offenen) ```-Codeblocks steht.
    fn in_code_block(&self) -> bool {
        let mut inside = false;
        for line in self.text[..self.caret].split('\n') {
            let t = line.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                inside = !inside;
            }
        }
        inside
    }
}

/// Pro-Frame-Kontext, der den Renderer, die Eingaben und den persistenten
/// Zustand bündelt.
pub struct Ui<'a> {
    r: &'a mut dyn Renderer,
    input: &'a FrameInput,
    state: &'a mut UiState,
    theme: Theme,
    /// Aktiver Token-Satz (für Akzent-/Dialog-Flächen, die der projizierte
    /// [`Theme`] nicht abdeckt).
    tokens: Tokens,
    typo: Typography,
}

/// Optionaler Status-Indikator rechts in einem Listeneintrag (Sidebar).
#[derive(Clone, Copy)]
pub enum ItemStatus {
    /// Kein Indikator (Verhalten wie `list_item`).
    None,
    /// Pulsierender Punkt (z. B. laufender Call). `phase` in `[0,1)`.
    Pulse { color: Color, phase: f32 },
    /// Statischer gefüllter Punkt (z. B. „busy"/online).
    Dot { color: Color },
}

impl<'a> Ui<'a> {
    pub fn new(r: &'a mut dyn Renderer, input: &'a FrameInput, state: &'a mut UiState) -> Self {
        state.blink_secs += input.dt;
        // Widget-Theme aus den aktiven Tokens projizieren — so erben alle
        // `self.theme.*`-Lesestellen automatisch das aktuelle Erscheinungsbild.
        let tokens = *r.tokens();
        let typo = *r.typography();
        let theme = Theme {
            button: tokens.bg_button,
            button_hover: tokens.bg_button_hover,
            button_active: tokens.bg_button_active,
            item_hover: tokens.item_hover,
            item_selected: tokens.item_selected,
            input_bg: tokens.bg_input,
            input_bg_focused: tokens.bg_input_focused,
            text: tokens.text,
            text_muted: tokens.text_muted,
            font_size: typo.body(),
        };
        Self {
            r,
            input,
            state,
            theme,
            tokens,
            typo,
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
        // Letztes interagiertes Widget merken (Grundlage für `tooltip`).
        self.state.last_id = Some(id);
        self.state.last_rect = rect;
        self.state.last_hover = hover;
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

    /// Meldet einen Tooltip für das **zuletzt gezeichnete** Widget an (egui-Stil:
    /// direkt nach `button`/`rail_button`/… aufrufen). Wird er gehovert, zeigt
    /// [`draw_tooltips`] nach kurzer Verzögerung eine Beschreibung. Gilt für jedes
    /// Widget, das über [`Ui::interact`] läuft.
    pub fn tooltip(&mut self, text: &str) {
        if self.state.last_hover {
            if let Some(id) = self.state.last_id {
                self.state.tip_candidate = Some((id, self.state.last_rect, text.to_string()));
            }
        }
    }

    /// Aktualisiert den Tastatur-Fokus anhand eines Klicks: Klick auf das Widget
    /// fokussiert es, Klick daneben entzieht ihm den Fokus. Hält Maus- und
    /// Tastatur-Fokus über alle fokussierbaren Widgets (Textfeld, Checkbox, Button)
    /// kohärent.
    fn focus_on_click(&mut self, id: Id, hover: bool) {
        if self.input.mouse_pressed {
            if hover {
                self.state.focused = Some(id);
            } else if self.state.focused == Some(id) {
                self.state.focused = None;
            }
        }
    }

    /// `true`, wenn das fokussierte Widget in diesem Frame per **Leertaste** oder
    /// **Enter** ausgelöst wird (Aktivierungstasten für Nicht-Text-Widgets).
    fn activated_by_key(&self, focused: bool) -> bool {
        focused
            && self
                .input
                .keys
                .iter()
                .any(|kp| matches!(kp.key, Key::Space | Key::Enter))
    }

    /// Zeichnet den Tastatur-Fokus-Ring hinter `rect` (sichtbarer Fokus-Indikator).
    fn draw_focus_ring(&mut self, rect: Rect) {
        let ring = Rect::new(rect.x - 3.0, rect.y - 3.0, rect.w + 6.0, rect.h + 6.0);
        self.r.fill_rect(ring, self.tokens.focus_ring);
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

    /// Klassischer Button. Tastatur-bedienbar wie die [`Ui::checkbox`]: per Tab
    /// fokussierbar (vom Aufrufer in die Fokus-Reihenfolge aufnehmen) und mit
    /// **Leertaste** oder **Enter** auslösbar; ein Fokus-Ring zeigt den
    /// Tastatur-Fokus. Gibt `true` zurück, wenn in diesem Frame ausgelöst (Klick
    /// oder Tastatur).
    pub fn button(&mut self, id: Id, rect: Rect, label: &str) -> bool {
        let (hover, mouse_clicked) = self.interact(id, rect);
        self.focus_on_click(id, hover);
        let focused = self.state.focused == Some(id);
        let clicked = mouse_clicked || self.activated_by_key(focused);

        // Fokus-Ring hinter dem Button (sichtbarer Tastatur-Fokus).
        if focused {
            self.draw_focus_ring(rect);
        }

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

    /// Button mit zentriertem Lucide-[`Icon`] statt Textbeschriftung. Nimmt
    /// **keinen** Tastaturfokus (damit Toolbar-Klicks den Composer-Fokus nicht
    /// stehlen). Für eine Beschreibung direkt danach [`Ui::tooltip`] aufrufen.
    pub fn icon_button(&mut self, id: Id, rect: Rect, icon: Icon) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        let bg = if self.state.active == Some(id) && hover {
            self.theme.button_active
        } else if hover {
            self.theme.button_hover
        } else {
            self.theme.button
        };
        self.r.fill_rect(rect, bg);
        let color = if hover {
            self.theme.text
        } else {
            self.theme.text_muted
        };
        self.r.draw_icon(icon, rect, color);
        clicked
    }

    /// Akzentuierter „Senden"-Button im Slack-Stil (unten rechts im Composer):
    /// kräftig eingefärbt, solange `enabled` (Composer nicht leer), sonst gedämpft
    /// und inaktiv. Abgerundete Ecken. Gibt `true` bei Klick zurück (nur aktiv).
    pub fn send_button(&mut self, id: Id, rect: Rect, label: &str, enabled: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        if !enabled {
            self.r.fill_round_rect(rect, 6.0, self.theme.button);
            let color = self.theme.text_muted;
            self.draw_centered(rect, label, color);
            return false;
        }
        let fill = if self.state.active == Some(id) && hover {
            self.tokens.accent_active
        } else if hover {
            self.tokens.accent_hover
        } else {
            self.tokens.accent
        };
        self.r.fill_round(rect, 6.0, &fill);
        let color = self.tokens.text_on_accent;
        self.draw_centered(rect, label, color);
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

    /// Wie [`Ui::list_item`], aber mit optionalem Status-Punkt rechts (aktiver
    /// Call = grün pulsierend, „busy" = statischer Punkt). Additiv — bricht keine
    /// bestehenden `list_item`-Aufrufe.
    pub fn list_item_with_status(
        &mut self,
        id: Id,
        rect: Rect,
        label: &str,
        selected: bool,
        status: ItemStatus,
    ) -> bool {
        let clicked = self.list_item(id, rect, label, selected);
        match status {
            ItemStatus::None => {}
            ItemStatus::Dot { color } => self.draw_status_dot(rect, color, 1.0),
            ItemStatus::Pulse { color, phase } => {
                // Ruhiger Sinus-Puls auf der Deckkraft.
                let s = 0.5 + 0.5 * (phase * std::f32::consts::TAU).sin();
                self.draw_status_dot(rect, color, 0.5 + 0.5 * s);
            }
        }
        clicked
    }

    /// Zeichnet einen kleinen, runden Status-Punkt am rechten Rand von `rect`.
    /// `intensity` (0..1) skaliert die Deckkraft (für den Puls-Effekt).
    fn draw_status_dot(&mut self, rect: Rect, color: Color, intensity: f32) {
        let d = 8.0;
        let dot = Rect::new(
            rect.x + rect.w - d - 10.0,
            rect.y + (rect.h - d) * 0.5,
            d,
            d,
        );
        let a = (color.a as f32 * intensity.clamp(0.0, 1.0)).round() as u8;
        self.r.fill_round_rect(dot, d * 0.5, Color { a, ..color });
    }

    /// Aufklappbarer Sidebar-Gruppenkopf im Slack-Stil: Chevron + dezentes Label
    /// links, ein „+"-Button rechts. Gibt `(toggled, plus_clicked)` zurück —
    /// `toggled`, wenn die Zeile (zum Auf-/Zuklappen) geklickt wurde, und
    /// `plus_clicked` für den „+"-Button. `expanded` steuert die Chevron-Richtung.
    ///
    /// Der „+" wird **zuerst** verarbeitet: dank der `active`-Sperre in
    /// [`Ui::interact`] beansprucht ein Druck auf den „+" die Interaktion, sodass
    /// derselbe Klick nicht zusätzlich den Header-Toggle auslöst.
    pub fn group_header(
        &mut self,
        header_id: Id,
        plus_id: Id,
        plus_tooltip: &str,
        rect: Rect,
        label: &str,
        expanded: bool,
    ) -> (bool, bool) {
        let size = 22.0;
        let plus_rect = Rect::new(
            rect.x + rect.w - size - 2.0,
            rect.y + (rect.h - size) * 0.5,
            size,
            size,
        );

        // „+" zuerst (Interaktion), damit ein Klick darauf den Header-Toggle nicht
        // mit auslöst. Tooltip direkt danach anmelden, solange `last_*` den „+" meint.
        let (plus_hover, plus_clicked) = self.interact(plus_id, plus_rect);
        self.tooltip(plus_tooltip);
        let (head_hover, head_clicked) = self.interact(header_id, rect);

        // Hover-Highlight für die ganze Zeile (wie list_item).
        if head_hover {
            self.r.fill_rect(rect, self.theme.item_hover);
        }

        // Chevron links, gedämpft.
        let chevron = if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let chev_rect = Rect::new(rect.x + 4.0, rect.y, 16.0, rect.h);
        self.r.draw_icon(chevron, chev_rect, self.theme.text_muted);

        // Label dezent und etwas kleiner.
        let label_size = self.theme.font_size - 2.0;
        let (_, th) = self.r.measure_text(label, label_size, None);
        self.r.draw_text(
            label,
            (rect.x + 24.0, rect.y + (rect.h - th) * 0.5),
            label_size,
            self.theme.text_muted,
            None,
        );

        // „+"-Button obendrauf: Hintergrund nur bei direktem Hover (sonst transparent).
        if self.state.active == Some(plus_id) && plus_hover {
            self.r.fill_round_rect(plus_rect, 4.0, self.theme.button_active);
        } else if plus_hover {
            self.r.fill_round_rect(plus_rect, 4.0, self.theme.button_hover);
        }
        let plus_color = if plus_hover {
            self.theme.text
        } else {
            self.theme.text_muted
        };
        self.r.draw_icon(Icon::Plus, plus_rect, plus_color);

        (head_clicked, plus_clicked)
    }

    /// Runder/quadratischer Icon-Button für die Server-Leiste; zeigt ein
    /// Initial-Zeichen. Gibt `true` bei Klick zurück.
    pub fn rail_button(&mut self, id: Id, rect: Rect, initial: &str, selected: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        let text = if selected {
            // Aktiver Server-Button trägt die Akzent-Identität (ggf. Verlauf).
            let fill = self.tokens.accent;
            self.r.fill_round(rect, 12.0, &fill);
            self.tokens.text_on_accent
        } else {
            let bg = if hover {
                self.theme.button_hover
            } else {
                self.theme.button
            };
            self.r.fill_round_rect(rect, 12.0, bg);
            self.theme.text
        };
        self.draw_centered(rect, initial, text);
        clicked
    }

    /// Dünne Trennlinie in der Token-Trennfarbe (z. B. zwischen Tab-Leiste und
    /// Inhalt im Settings-Dialog).
    pub fn divider(&mut self, rect: Rect) {
        self.r.fill_rect(rect, self.tokens.divider);
    }

    /// Zentrierter Text (öffentlicher Wrapper um die interne Zentrierung — für
    /// leere States à la „Noch nicht implementiert").
    pub fn label_centered(&mut self, rect: Rect, text: &str, color: Color) {
        self.draw_centered(rect, text, color);
    }

    /// Segment-Button (Auswahl-Reihe): bei `selected` in Akzentfarbe mit
    /// Kontrasttext, sonst neutral wie ein normaler Button. Zentrierter Text,
    /// abgerundet. Gibt `true` bei Klick zurück.
    pub fn segmented_button(&mut self, id: Id, rect: Rect, label: &str, selected: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        let color = if selected {
            let fill = self.tokens.accent;
            self.r.fill_round(rect, 6.0, &fill);
            self.tokens.text_on_accent
        } else {
            let bg = if self.state.active == Some(id) && hover {
                self.theme.button_active
            } else if hover {
                self.theme.button_hover
            } else {
                self.theme.button
            };
            self.r.fill_round_rect(rect, 6.0, bg);
            self.theme.text
        };
        self.draw_centered(rect, label, color);
        clicked
    }

    /// Farbschema-Kachel: zeigt eine [`Fill`] (solide oder Verlauf) als Vorschau,
    /// bei `selected` mit Akzent-Auswahlrahmen. Gibt `true` bei Klick zurück.
    pub fn swatch(&mut self, id: Id, rect: Rect, fill: &Fill, selected: bool) -> bool {
        let (hover, clicked) = self.interact(id, rect);
        if selected {
            let ring = Rect::new(rect.x - 3.0, rect.y - 3.0, rect.w + 6.0, rect.h + 6.0);
            self.r.fill_round_rect(ring, 9.0, self.tokens.focus_ring);
        } else if hover {
            let ring = Rect::new(rect.x - 2.0, rect.y - 2.0, rect.w + 4.0, rect.h + 4.0);
            self.r.fill_round_rect(ring, 8.0, self.theme.button_hover);
        }
        self.r.fill_round(rect, 6.0, fill);
        clicked
    }

    /// Kontrollkästchen mit Label rechts. Tastatur-bedienbar: per Tab fokussierbar
    /// (vom Aufrufer in die Fokus-Reihenfolge aufnehmen) und mit **Leertaste** oder
    /// **Enter** umschaltbar; ein Fokus-Ring zeigt den Tastatur-Fokus. Gibt `true`
    /// zurück, wenn in diesem Frame umgeschaltet wurde — der Aufrufer kippt den
    /// `bool` selbst.
    pub fn checkbox(&mut self, id: Id, rect: Rect, label: &str, checked: bool) -> bool {
        let (hover, mouse_clicked) = self.interact(id, rect);

        // Fokus-Semantik analog zu Textfeldern/Buttons: Klick darauf fokussiert,
        // Klick daneben entzieht den Fokus — Maus- und Tastatur-Fokus bleiben kohärent.
        self.focus_on_click(id, hover);
        let focused = self.state.focused == Some(id);

        // Tastatur: Leertaste/Enter schalten das fokussierte Kästchen um.
        let toggled = mouse_clicked || self.activated_by_key(focused);

        let box_size = (rect.h - 8.0).clamp(14.0, 22.0);
        let box_rect = Rect::new(rect.x, rect.y + (rect.h - box_size) * 0.5, box_size, box_size);

        // Fokus-Ring hinter dem Kästchen (sichtbarer Tastatur-Fokus).
        if focused {
            self.draw_focus_ring(box_rect);
        }

        let bg = if checked {
            self.theme.button_active
        } else if hover {
            self.theme.input_bg_focused
        } else {
            self.theme.input_bg
        };
        self.r.fill_rect(box_rect, bg);
        if checked {
            let color = self.theme.text;
            self.r.draw_icon(Icon::Check, box_rect, color);
        }
        let color = if hover || focused {
            self.theme.text
        } else {
            self.theme.text_muted
        };
        let lx = box_rect.x + box_size + 10.0;
        let fsize = self.theme.font_size;
        let (_, th) = self.r.measure_text(label, fsize, None);
        self.r
            .draw_text(label, (lx, rect.y + (rect.h - th) * 0.5), fsize, color, None);
        toggled
    }

    /// Vertikaler Zieh-Griff (z. B. zum Verbreitern der Sidebar). Hält das Ziehen
    /// über [`UiState`] (`active`), sodass es weiterläuft, auch wenn der Cursor den
    /// schmalen Griff verlässt. Der Aufrufer wertet [`DragState`] aus und berechnet
    /// die neue Breite selbst (Clamp auf Min/Max liegt beim Aufrufer).
    pub fn drag_handle(&mut self, id: Id, rect: Rect) -> DragState {
        let was_active = self.state.active == Some(id);
        let hover = self.hovered(rect);
        let mut released = false;
        if was_active {
            if self.input.mouse_released {
                self.state.active = None;
                released = true;
            }
        } else if self.state.active.is_none() && hover && self.input.mouse_pressed {
            self.state.active = Some(id);
        }
        // `released` zählt noch als Drag-Frame, damit der Aufrufer die Endbreite setzt.
        let dragging = self.state.active == Some(id) || released;
        DragState {
            hovering: hover,
            dragging,
            released,
            mouse_x: self.input.mouse.0,
        }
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
        self.focus_on_click(id, hover);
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
        let caret_visible = (self.state.blink_secs % (CARET_BLINK_SECS * 2.0)) < CARET_BLINK_SECS;
        if focused && caret_visible {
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

    /// Mehrzeiliger Composer (Markup-Quelle) mit Soft-Wrap, Auswahl und
    /// vertikaler Navigation. **Enter** sendet, **Shift+Enter** fügt einen
    /// Zeilenumbruch ein. `area` ist der gesamte Editierbereich (logische px);
    /// der Aufrufer kann ihn mit [`composer_content_height`] vorab dimensionieren.
    pub fn composer(
        &mut self,
        id: Id,
        area: Rect,
        bottom_inset: f32,
        c: &mut Composer,
        placeholder: &str,
    ) -> ComposerAction {
        let theme = self.theme;
        let selection = self.tokens.selection;
        let input: &FrameInput = self.input;
        let blink = self.state.blink_secs;

        // Ein Klick irgendwo in der Karte (auch in der Senden-Zeile) hält den
        // Fokus auf dem Composer; nur Klicks im Textbereich versetzen den Caret.
        let card_hover = self.hovered(area);
        self.focus_on_click(id, card_hover);
        let focused = self.state.focused == Some(id);

        let font = theme.font_size;
        let line_h = self.r.line_height(font);
        let pad = 10.0;
        let inner_x = area.x + pad;
        let inner_y = area.y + 6.0;
        let inner_w = (area.w - pad * 2.0).max(8.0);
        // Textbereich = Karte ohne den unten reservierten Streifen (Leerzeile +
        // Senden-Zeile); dort wird Text editiert, gezeichnet und geklickt.
        let text_h = (area.h - bottom_inset).max(line_h + 12.0);
        let view_h = (text_h - 12.0).max(line_h);
        let text_hover = card_hover && input.mouse.1 < area.y + text_h;

        // Disjunkte Felder von `self` neu ausleihen, damit Mess-Closure (r) und
        // Zustandsänderungen (state) nebeneinander bestehen.
        let r: &mut dyn Renderer = self.r;
        let state: &mut UiState = self.state;

        let mut submitted = false;
        let mut changed = false;

        let (rows, caret_cr, caret_cx) = {
            let mut meas = |s: &str| r.measure_text(s, font, None).0;
            let rows = wrap_rows(&c.text, inner_w, &mut meas);

            // Maus: Klick setzt Caret, Ziehen erweitert die Auswahl.
            if text_hover && input.mouse_pressed {
                state.active = Some(id);
                state.focused = Some(id);
                let extend = input.keys.iter().any(|k| k.shift);
                let byte = byte_at_point(
                    &c.text,
                    &rows,
                    inner_x,
                    inner_y - c.scroll_y,
                    line_h,
                    input.mouse,
                    &mut meas,
                );
                c.set_caret(byte, extend);
            } else if state.active == Some(id) && input.mouse_down {
                let byte = byte_at_point(
                    &c.text,
                    &rows,
                    inner_x,
                    inner_y - c.scroll_y,
                    line_h,
                    input.mouse,
                    &mut meas,
                );
                c.set_caret(byte, true);
            }
            if state.active == Some(id) && input.mouse_released {
                state.active = None;
            }

            if focused {
                if let Some(p) = &input.paste {
                    if !p.is_empty() {
                        c.insert_str(p);
                        changed = true;
                    }
                }
                if !input.text.is_empty() {
                    c.insert_str(&input.text);
                    changed = true;
                }
                for kp in &input.keys {
                    match kp.key {
                        Key::Enter => {
                            if kp.shift {
                                c.insert_str("\n");
                                changed = true;
                            } else if c.handle_enter() {
                                submitted = true;
                            } else {
                                changed = true;
                            }
                        }
                        Key::Backspace => {
                            c.backspace();
                            changed = true;
                        }
                        Key::Delete => {
                            c.delete();
                            changed = true;
                        }
                        Key::Left => c.move_left(kp.shift),
                        Key::Right => c.move_right(kp.shift),
                        Key::Up => move_vert(c, &rows, -1, &mut meas, kp.shift),
                        Key::Down => move_vert(c, &rows, 1, &mut meas, kp.shift),
                        Key::Home => {
                            let (ri, _) = caret_row_x(&c.text, &rows, c.caret, &mut meas);
                            c.set_caret(rows[ri].start, kp.shift);
                        }
                        Key::End => {
                            let (ri, _) = caret_row_x(&c.text, &rows, c.caret, &mut meas);
                            let end = rows[ri].end;
                            c.set_caret(end, kp.shift);
                        }
                        Key::Tab => {
                            if kp.shift {
                                c.dedent();
                            } else {
                                c.indent();
                            }
                            changed = true;
                        }
                        Key::SelectAll => c.select_all(),
                        Key::Escape => state.focused = None,
                        _ => {}
                    }
                }
            }

            // Nach Bearbeitung neu umbrechen und Caret-Position bestimmen.
            let rows = wrap_rows(&c.text, inner_w, &mut meas);
            let (cr, cx) = caret_row_x(&c.text, &rows, c.caret, &mut meas);
            (rows, cr, cx)
        };

        // Scrollen, damit der Caret sichtbar bleibt.
        let caret_top = caret_cr as f32 * line_h;
        if caret_top - c.scroll_y < 0.0 {
            c.scroll_y = caret_top;
        }
        if caret_top + line_h - c.scroll_y > view_h {
            c.scroll_y = caret_top + line_h - view_h;
        }
        let total_h = rows.len() as f32 * line_h;
        c.scroll_y = c.scroll_y.clamp(0.0, (total_h - view_h).max(0.0));

        // Zeichnen.
        let bg = if focused {
            theme.input_bg_focused
        } else {
            theme.input_bg
        };
        r.fill_rect(area, bg);
        // Text nur im oberen Textbereich zeichnen; Leerzeile + Senden-Zeile bleiben frei.
        let text_clip = Rect::new(area.x, area.y, area.w, text_h);
        r.set_clip(Some(text_clip));
        if c.text.is_empty() && !focused {
            r.draw_text(placeholder, (inner_x, inner_y), font, theme.text_muted, None);
        } else {
            let sel = c.selection();
            for (ri, row) in rows.iter().enumerate() {
                let ry = inner_y + ri as f32 * line_h - c.scroll_y;
                if ry + line_h < area.y || ry > area.y + text_h {
                    continue;
                }
                if let Some((ss, se)) = sel {
                    let a = ss.clamp(row.start, row.end);
                    let b = se.clamp(row.start, row.end);
                    if b > a {
                        let x0 = inner_x + r.measure_text(&c.text[row.start..a], font, None).0;
                        let x1 = inner_x + r.measure_text(&c.text[row.start..b], font, None).0;
                        r.fill_rect(Rect::new(x0, ry, (x1 - x0).max(2.0), line_h), selection);
                    }
                }
                r.draw_text(&c.text[row.start..row.end], (inner_x, ry), font, theme.text, None);
            }
            let caret_visible =
                focused && (blink % (CARET_BLINK_SECS * 2.0)) < CARET_BLINK_SECS;
            if caret_visible {
                let cy = inner_y + caret_cr as f32 * line_h - c.scroll_y;
                r.fill_rect(Rect::new(inner_x + caret_cx, cy, 2.0, line_h), theme.text);
            }
        }
        r.set_clip(None);

        ComposerAction { submitted, changed }
    }

    /// Modaler Dialog (egui-`Window`-artig). Zeichnet den abgedunkelten
    /// Hintergrund, ein zentriertes, abgerundetes Panel mit Rahmen, die
    /// Titelzeile samt Schließen-Button (✕) und — falls gesetzt — eine
    /// Statuszeile; der `body`-Closure füllt den Innenbereich (er erhält das
    /// `Ui` und das Body-[`Rect`], dessen `x`/`y` die obere linke Ecke des
    /// Inhalts markieren). Schließt bei ✕, **Escape** oder Klick auf den
    /// Hintergrund (Letzteres nur, wenn [`Dialog::dismiss_on_backdrop`]).
    ///
    /// `id` ist die Widget-ID des Schließen-Buttons — von den Body-IDs
    /// verschieden wählen. Da der Dialog modal ist, wird er typischerweise
    /// zuletzt im Frame gezeichnet (über dem restlichen Inhalt).
    pub fn dialog<R>(
        &mut self,
        id: Id,
        dlg: &Dialog,
        body: impl FnOnce(&mut Ui<'a>, Rect) -> R,
    ) -> DialogResponse<R> {
        let (vw, vh) = (self.input.viewport.0 as f32, self.input.viewport.1 as f32);
        let title_size = self.typo.dialog_title();

        // Abgedunkelter Hintergrund über dem gesamten Fenster.
        self.r
            .fill_rect(Rect::new(0.0, 0.0, vw, vh), self.tokens.overlay_backdrop);

        // Zentriertes Panel, in den Sichtbereich geklemmt, auf ganze px gerundet.
        let pw = dlg.width.min(vw - 40.0).max(120.0);
        let ph = dlg.height.min(vh - 40.0).max(120.0);
        let px = ((vw - pw) * 0.5).round();
        let py = ((vh - ph) * 0.5).round();
        let panel = Rect::new(px, py, pw, ph);

        // Rahmen (leicht größer) + Fläche, beide mit abgerundeten Ecken.
        self.r.fill_round_rect(
            Rect::new(px - 1.0, py - 1.0, pw + 2.0, ph + 2.0),
            DIALOG_RADIUS + 1.0,
            self.tokens.border,
        );
        self.r.fill_round_rect(panel, DIALOG_RADIUS, self.tokens.bg_panel);

        // Titel (vertikal in der Titelzeile zentriert).
        if !dlg.title.is_empty() {
            let (_, th) = self.r.measure_text(dlg.title, title_size, None);
            let ty = py + (DIALOG_TITLE_H - th) * 0.5;
            self.r.draw_text(
                dlg.title,
                (px + DIALOG_PAD, ty),
                title_size,
                self.tokens.text_title,
                None,
            );
        }

        // Trennlinie unter dem Titel.
        self.r.fill_rect(
            Rect::new(px + DIALOG_PAD, py + DIALOG_TITLE_H, pw - DIALOG_PAD * 2.0, 1.0),
            self.tokens.divider,
        );

        // Schließen-Button (✕) oben rechts.
        let close_rect = Rect::new(px + pw - 38.0, py + 12.0, 26.0, 26.0);
        let mut closed = self.icon_button(id, close_rect, Icon::X);
        self.tooltip("Schließen");

        // Innenbereich zwischen Titelzeile und (optionaler) Statuszeile.
        let status_h = if dlg.status.is_empty() {
            0.0
        } else {
            DIALOG_STATUS_H
        };
        let body_top = py + DIALOG_TITLE_H + 2.0;
        let body_rect = Rect::new(
            px + DIALOG_PAD,
            body_top,
            (pw - DIALOG_PAD * 2.0).max(0.0),
            (py + ph - status_h - body_top).max(0.0),
        );
        let inner = body(self, body_rect);

        // Statuszeile am unteren Rand.
        if !dlg.status.is_empty() {
            let color = if dlg.status_error {
                self.tokens.text_error
            } else {
                self.theme.text_muted
            };
            let status_size = self.typo.dialog_status();
            let lh = self.r.line_height(status_size);
            let sy = py + ph - DIALOG_STATUS_H + (DIALOG_STATUS_H - lh) * 0.5;
            self.r
                .draw_text(dlg.status, (px + DIALOG_PAD, sy), status_size, color, None);
        }

        // Schließen per Escape oder Klick auf den abgedunkelten Hintergrund.
        let esc = self.input.keys.iter().any(|k| k.key == Key::Escape);
        let backdrop = dlg.dismiss_on_backdrop
            && self.input.mouse_pressed
            && !panel.contains(self.input.mouse.0, self.input.mouse.1);
        closed = closed || esc || backdrop;

        DialogResponse { closed, inner }
    }
}

// --- Mehrzeiliges Layout (rein, testbar) ---

/// Eine sichtbare Zeile als Byte-Bereich `[start, end)` in den Composer-Text.
/// Bei Soft-Umbruch ist `end` der Beginn der nächsten Zeile (das Trennzeichen
/// bleibt am Zeilenende); bei hartem Umbruch (`\n`) liegt `end` vor dem `\n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    start: usize,
    end: usize,
}

/// Bricht `text` an Wortgrenzen auf Zeilen der Breite `wrap_w` um (überlange
/// Wörter werden hart getrennt). `measure` liefert die logische Breite eines
/// Teilstrings.
fn wrap_rows(text: &str, wrap_w: f32, measure: &mut dyn FnMut(&str) -> f32) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut line_start = 0usize;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            ranges.push((line_start, idx));
            line_start = idx + 1;
        }
    }
    ranges.push((line_start, text.len()));
    for (ls, le) in ranges {
        wrap_line(text, ls, le, wrap_w, &mut *measure, &mut rows);
    }
    if rows.is_empty() {
        rows.push(Row { start: 0, end: 0 });
    }
    rows
}

fn wrap_line(
    text: &str,
    ls: usize,
    le: usize,
    wrap_w: f32,
    measure: &mut dyn FnMut(&str) -> f32,
    rows: &mut Vec<Row>,
) {
    if ls == le || wrap_w <= 0.0 {
        rows.push(Row { start: ls, end: le });
        return;
    }
    let mut row_start = ls;
    let mut break_pt: Option<usize> = None; // Beginn der nächsten Zeile nach einem Space
    let mut idx = ls;
    while idx < le {
        let ch = text[idx..].chars().next().unwrap();
        let next = idx + ch.len_utf8();
        let overflow = idx > row_start && measure(&text[row_start..next]) > wrap_w;
        if overflow {
            match break_pt {
                Some(bp) if bp > row_start => {
                    rows.push(Row {
                        start: row_start,
                        end: bp,
                    });
                    row_start = bp;
                    break_pt = None;
                    idx = bp;
                    continue;
                }
                _ => {
                    rows.push(Row {
                        start: row_start,
                        end: idx,
                    });
                    row_start = idx;
                    break_pt = None;
                    continue;
                }
            }
        }
        if ch == ' ' {
            break_pt = Some(next);
        }
        idx = next;
    }
    rows.push(Row {
        start: row_start,
        end: le,
    });
}

/// Zeile + X-Position (logische px ab Zeilenanfang) des Carets.
fn caret_row_x(
    text: &str,
    rows: &[Row],
    caret: usize,
    measure: &mut dyn FnMut(&str) -> f32,
) -> (usize, f32) {
    let ri = rows.iter().rposition(|r| r.start <= caret).unwrap_or(0);
    let row = rows[ri];
    let end = caret.clamp(row.start, row.end);
    (ri, measure(&text[row.start..end]))
}

/// Byte-Offset in `row`, das `want_x` (logische px ab Zeilenanfang) am nächsten kommt.
fn byte_in_row_at_x(
    text: &str,
    row: Row,
    want_x: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> usize {
    let mut best = row.start;
    let mut best_d = f32::INFINITY;
    let mut b = row.start;
    loop {
        let d = (measure(&text[row.start..b]) - want_x).abs();
        if d < best_d {
            best_d = d;
            best = b;
        }
        if b >= row.end {
            break;
        }
        let clen = text[b..].chars().next().map_or(1, char::len_utf8);
        b = (b + clen).min(row.end);
    }
    best
}

fn byte_at_point(
    text: &str,
    rows: &[Row],
    inner_x: f32,
    content_top: f32,
    line_h: f32,
    point: (f32, f32),
    measure: &mut dyn FnMut(&str) -> f32,
) -> usize {
    let rel = ((point.1 - content_top) / line_h).floor();
    let ri = (rel as isize).clamp(0, rows.len() as isize - 1) as usize;
    let want_x = (point.0 - inner_x).max(0.0);
    byte_in_row_at_x(text, rows[ri], want_x, measure)
}

fn move_vert(
    c: &mut Composer,
    rows: &[Row],
    dir: isize,
    measure: &mut dyn FnMut(&str) -> f32,
    extend: bool,
) {
    let (cr, cx) = caret_row_x(&c.text, rows, c.caret, &mut *measure);
    let want_x = c.pref_x.unwrap_or(cx);
    let target = (cr as isize + dir).clamp(0, rows.len() as isize - 1) as usize;
    let byte = byte_in_row_at_x(&c.text, rows[target], want_x, &mut *measure);
    c.set_caret(byte, extend);
    c.pref_x = Some(want_x);
}

fn line_start(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())]
        .rfind('\n')
        .map_or(0, |p| p + 1)
}

/// Erkennt, ob `line` ein Listen-/Zitat-Item ist. Rückgabe:
/// `(Bytelänge des Marker-Präfixes, Item ist leer, Präfix der Folgezeile)`.
/// Behandelt `- `/`* `/`+ ` (Aufzählung), `N. `/`N) ` (nummeriert, wird
/// hochgezählt) und `> ` (Zitat) — jeweils mit erhaltener Einrückung.
fn list_continuation(line: &str) -> Option<(usize, bool, String)> {
    let indent_len = line.len() - line.trim_start_matches(' ').len();
    let indent = &line[..indent_len];
    let rest = &line[indent_len..];

    for bullet in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            return Some((
                indent_len + bullet.len(),
                after.trim().is_empty(),
                format!("{indent}{bullet}"),
            ));
        }
    }
    if let Some(after) = rest.strip_prefix("> ") {
        return Some((
            indent_len + 2,
            after.trim().is_empty(),
            format!("{indent}> "),
        ));
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let after_digits = &rest[digits..];
        for sep in [". ", ") "] {
            if let Some(after) = after_digits.strip_prefix(sep) {
                let num: u64 = rest[..digits].parse().unwrap_or(1);
                return Some((
                    indent_len + digits + sep.len(),
                    after.trim().is_empty(),
                    format!("{indent}{}{sep}", num + 1),
                ));
            }
        }
    }
    None
}

/// Berechnet die gewünschte Composer-Höhe (logische px): so hoch wie der Inhalt,
/// aber höchstens `max_lines` Zeilen. Vom Aufrufer genutzt, um `area` zu setzen.
#[must_use]
pub fn composer_content_height(
    c: &Composer,
    inner_w: f32,
    font_size: f32,
    max_lines: usize,
    r: &mut dyn Renderer,
) -> f32 {
    let line_h = r.line_height(font_size);
    let rows = {
        let mut meas = |s: &str| r.measure_text(s, font_size, None).0;
        wrap_rows(&c.text, inner_w, &mut meas)
    };
    let n = rows.len().clamp(1, max_lines.max(1));
    n as f32 * line_h + 12.0
}

/// Zeichnet den verzögerten Hover-Tooltip — **am Frame-Ende** aufzurufen (nach
/// allen Widgets/Overlays), damit er über allem liegt. Verwaltet selbst die
/// Verweildauer; erscheint erst nach [`TOOLTIP_DELAY`].
pub fn draw_tooltips(state: &mut UiState, input: &FrameInput, r: &mut dyn Renderer) {
    match state.tip_candidate.take() {
        Some((id, rect, text)) => {
            if state.tip_id == Some(id) {
                state.tip_secs += input.dt;
            } else {
                state.tip_id = Some(id);
                state.tip_secs = 0.0;
            }
            if state.tip_secs >= TOOLTIP_DELAY {
                draw_tooltip_box(r, rect, &text, input.viewport);
            }
        }
        None => {
            state.tip_id = None;
            state.tip_secs = 0.0;
        }
    }
}

fn draw_tooltip_box(r: &mut dyn Renderer, anchor: Rect, text: &str, viewport: (u32, u32)) {
    const SIZE: f32 = 13.0;
    const PAD_X: f32 = 8.0;
    const PAD_Y: f32 = 5.0;
    let (tw, th) = r.measure_text(text, SIZE, None);
    let bw = tw + PAD_X * 2.0;
    let bh = th + PAD_Y * 2.0;
    let (vw, vh) = (viewport.0 as f32, viewport.1 as f32);

    // Bevorzugt über dem Widget, sonst darunter; in den Sichtbereich geklemmt.
    let mut bx = anchor.x + (anchor.w - bw) * 0.5;
    let mut by = anchor.y - bh - 6.0;
    if by < 4.0 {
        by = anchor.y + anchor.h + 6.0;
    }
    bx = bx.clamp(4.0, (vw - bw - 4.0).max(4.0));
    by = by.clamp(4.0, (vh - bh - 4.0).max(4.0));

    let border = Color::rgb(72, 78, 92);
    let bg = Color::rgb(20, 22, 28);
    let fg = Color::rgb(226, 229, 234);
    r.fill_rect(Rect::new(bx - 1.0, by - 1.0, bw + 2.0, bh + 2.0), border);
    r.fill_rect(Rect::new(bx, by, bw, bh), bg);
    r.draw_text(text, (bx + PAD_X, by + PAD_Y), SIZE, fg, None);
}

#[cfg(test)]
mod composer_tests {
    use super::*;

    /// Mess-Funktion für Tests: jede Zeichenanzahl zählt als 1 Breiteneinheit.
    fn char_measure(s: &str) -> f32 {
        s.chars().count() as f32
    }

    fn rows_of(text: &str, wrap_w: f32) -> Vec<(usize, usize)> {
        let mut m = char_measure;
        wrap_rows(text, wrap_w, &mut m)
            .into_iter()
            .map(|r| (r.start, r.end))
            .collect()
    }

    #[test]
    fn single_line_no_wrap() {
        assert_eq!(rows_of("hallo", 100.0), vec![(0, 5)]);
    }

    #[test]
    fn hard_newlines() {
        // "ab\ncd" → zwei Zeilen, \n nicht in den Bereichen.
        assert_eq!(rows_of("ab\ncd", 100.0), vec![(0, 2), (3, 5)]);
    }

    #[test]
    fn trailing_newline_makes_empty_row() {
        assert_eq!(rows_of("ab\n", 100.0), vec![(0, 2), (3, 3)]);
    }

    #[test]
    fn word_wrap_at_space() {
        // "aaa bbb" mit Breite 5 → bricht nach dem Space um.
        let r = rows_of("aaa bbb", 5.0);
        assert_eq!(r, vec![(0, 4), (4, 7)]);
    }

    #[test]
    fn long_word_hard_break() {
        // Ein einzelnes Wort breiter als die Zeile wird hart getrennt.
        let r = rows_of("aaaaaaa", 3.0);
        assert!(r.len() >= 2, "erwartet harten Umbruch: {r:?}");
        assert_eq!(r.first().unwrap().0, 0);
        assert_eq!(r.last().unwrap().1, 7);
    }

    #[test]
    fn empty_text_has_one_row() {
        assert_eq!(rows_of("", 100.0), vec![(0, 0)]);
    }

    #[test]
    fn caret_mapping_and_insert() {
        let mut c = Composer::new();
        c.insert_str("hallo");
        assert_eq!(c.caret, 5);
        c.move_left(false);
        c.move_left(false);
        assert_eq!(c.caret, 3);
        c.insert_str("X");
        assert_eq!(c.text(), "halXlo");
    }

    #[test]
    fn selection_replace_on_insert() {
        let mut c = Composer::new();
        c.insert_str("hello world");
        c.select_all();
        c.insert_str("hi");
        assert_eq!(c.text(), "hi");
    }

    #[test]
    fn wrap_selection_inline() {
        let mut c = Composer::new();
        c.insert_str("bold");
        c.select_all();
        c.wrap_selection("**", "**");
        assert_eq!(c.text(), "**bold**");
    }

    #[test]
    fn wrap_selection_empty_places_caret_between() {
        let mut c = Composer::new();
        c.wrap_selection("`", "`");
        assert_eq!(c.text(), "``");
        assert_eq!(c.caret, 1);
    }

    #[test]
    fn toggle_line_prefix_adds_and_removes() {
        let mut c = Composer::new();
        c.insert_str("a\nb");
        c.select_all();
        c.toggle_line_prefix("- ");
        assert_eq!(c.text(), "- a\n- b");
        c.select_all();
        c.toggle_line_prefix("- ");
        assert_eq!(c.text(), "a\nb");
    }

    #[test]
    fn enter_continues_bullet_list() {
        let mut c = Composer::new();
        c.insert_str("- erstes");
        let submit = c.handle_enter();
        assert!(!submit, "Enter in Liste sendet nicht");
        assert_eq!(c.text(), "- erstes\n- ");
    }

    #[test]
    fn enter_increments_ordered_list() {
        let mut c = Composer::new();
        c.insert_str("1. eins");
        assert!(!c.handle_enter());
        assert_eq!(c.text(), "1. eins\n2. ");
        c.insert_str("zwei");
        assert!(!c.handle_enter());
        assert_eq!(c.text(), "1. eins\n2. zwei\n3. ");
    }

    #[test]
    fn enter_on_empty_item_exits_list() {
        let mut c = Composer::new();
        c.insert_str("- ");
        let submit = c.handle_enter();
        assert!(!submit);
        assert_eq!(c.text(), "", "leeres Item verlässt die Liste");
    }

    #[test]
    fn enter_continues_quote_and_nested_indent() {
        let mut c = Composer::new();
        c.insert_str("> zitat");
        assert!(!c.handle_enter());
        assert_eq!(c.text(), "> zitat\n> ");

        let mut c2 = Composer::new();
        c2.insert_str("  - tief");
        assert!(!c2.handle_enter());
        assert_eq!(c2.text(), "  - tief\n  - ", "Einrückung bleibt erhalten");
    }

    #[test]
    fn enter_in_code_block_inserts_newline() {
        let mut c = Composer::new();
        c.insert_str("```\ncode");
        let submit = c.handle_enter();
        assert!(!submit, "Enter im Codeblock sendet nicht");
        assert_eq!(c.text(), "```\ncode\n");
    }

    #[test]
    fn enter_on_plain_line_submits() {
        let mut c = Composer::new();
        c.insert_str("hallo");
        assert!(c.handle_enter(), "normale Zeile sendet");
    }

    #[test]
    fn tab_at_line_start_inserts_four_spaces() {
        let mut c = Composer::new();
        c.indent();
        assert_eq!(c.text(), "    ");
        assert_eq!(c.caret, 4);
    }

    #[test]
    fn tab_aligns_to_next_tab_stop() {
        let mut c = Composer::new();
        c.insert_str("ab"); // Spalte 2
        c.indent();
        assert_eq!(c.text(), "ab  ", "füllt bis zum Tab-Stopp bei Spalte 4");
        c.indent();
        assert_eq!(c.text(), "ab      ", "nächster Tab-Stopp bei Spalte 8");
    }

    #[test]
    fn tab_indents_multiline_selection() {
        let mut c = Composer::new();
        c.insert_str("a\nb\nc");
        c.select_all();
        c.indent();
        assert_eq!(c.text(), "    a\n    b\n    c");
        // Auswahl bleibt über dem Block: erneutes Tab rückt weiter ein.
        c.indent();
        assert_eq!(c.text(), "        a\n        b\n        c");
    }

    #[test]
    fn tab_replaces_single_line_selection() {
        let mut c = Composer::new();
        c.insert_str("hello");
        c.select_all();
        c.indent();
        assert_eq!(c.text(), "    ", "einzeiliges Markieren wird durch Einrückung ersetzt");
    }

    #[test]
    fn shift_tab_dedents_current_line() {
        let mut c = Composer::new();
        c.insert_str("        code"); // 8 Leerzeichen
        c.dedent();
        assert_eq!(c.text(), "    code", "entfernt eine Tab-Ebene");
        c.dedent();
        assert_eq!(c.text(), "code");
        c.dedent();
        assert_eq!(c.text(), "code", "keine Einrückung mehr zu entfernen");
    }

    #[test]
    fn shift_tab_keeps_caret_in_line() {
        let mut c = Composer::new();
        c.insert_str("    xy"); // Caret am Ende (6)
        c.dedent();
        assert_eq!(c.text(), "xy");
        assert_eq!(c.caret, 2, "Caret folgt dem Text nach links");
    }

    #[test]
    fn shift_tab_dedents_multiline_selection() {
        let mut c = Composer::new();
        c.insert_str("    a\n  b\nc"); // unterschiedlich eingerückt
        c.select_all();
        c.dedent();
        assert_eq!(
            c.text(),
            "a\nb\nc",
            "entfernt bis zu vier führende Leerzeichen je Zeile"
        );
    }

    #[test]
    fn tab_indents_only_partial_selection() {
        // Markierung von Zeile 1 bis in Zeile 2 (mehrzeilig) → beide Zeilen.
        let mut c = Composer::new();
        c.insert_str("foo\nbar");
        c.sel_anchor = Some(1); // innerhalb "foo"
        c.caret = 5; // innerhalb "bar"
        c.indent();
        assert_eq!(c.text(), "    foo\n    bar");
    }
}
