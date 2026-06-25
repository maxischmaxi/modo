//! Renderer-Abstraktion. Die UI zeichnet ausschließlich gegen den
//! [`Renderer`]-Trait; das konkrete Backend ([`crate::backend::Sdl3Renderer`])
//! ist austauschbar.
//!
//! Koordinaten und Größen sind **logische** Pixel; das Backend rechnet sie über
//! den HiDPI-Skalierungsfaktor auf physische Pixel um.

use crate::geometry::{Color, Fill, Rect};
use crate::icons::Icon;
use crate::text::GlyphKey;
use crate::theme::{FontChoice, Tokens, Typography};

/// Gewünschte Form des Mauszeigers. Das Backend bildet sie auf einen System-
/// Cursor ab; Headless-/Test-Backends ignorieren sie (Default-No-op).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    /// Normaler Pfeil.
    #[default]
    Arrow,
    /// Horizontaler Resize-Pfeil (↔) — über einem vertikalen Zieh-Griff.
    ResizeH,
    /// Hand/Zeigefinger — über einem klickbaren Link.
    Pointer,
}

/// Schrift- und Dekorationsstil eines Inline-Spans (für Rich-Text-Nachrichten).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    /// Monospace-Familie (Code).
    pub mono: bool,
    pub underline: bool,
    pub strike: bool,
    /// Glyphenfarbe; `None` → vom Aufrufer beim Zeichnen vorgegebene Standardfarbe.
    pub color: Option<Color>,
    /// Hintergrund hinter dem Span (z. B. Inline-Code).
    pub background: Option<Color>,
}

/// Ein Stück Inline-Text mit einheitlichem Stil. Eine Folge davon bildet einen
/// umbrechbaren Absatz mit gemischten Stilen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineSpan {
    pub text: String,
    pub style: TextStyle,
}

impl InlineSpan {
    #[must_use]
    pub fn new(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

/// Ein platzierter, gerasterter Glyph (physische Pixel relativ zum Block-Ursprung).
#[derive(Debug, Clone, Copy)]
pub struct PlacedGlyph {
    pub key: GlyphKey,
    pub x: f32,
    pub y: f32,
    /// Glyphenfarbe (`None` → Standardfarbe beim Zeichnen).
    pub color: Option<Color>,
}

/// Art einer Dekoration: Hintergrund (hinter dem Text) oder Linie (Unter-/Durchstrich).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoKind {
    Background,
    Line,
}

/// Ein Dekorations-Rechteck (physische Pixel relativ zum Block-Ursprung).
#[derive(Debug, Clone, Copy)]
pub struct Decoration {
    pub kind: DecoKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: Option<Color>,
    /// Eckenradius (physische px). `0.0` → scharfkantig. Nur für `Background`
    /// genutzt (Inline-Code-„Pills").
    pub radius: f32,
}

/// Das Rechteck eines Spans innerhalb des umbrochenen Blocks (logische Pixel,
/// relativ zum Block-Ursprung) samt Span-Index — für Maus-Treffer (Links).
#[derive(Debug, Clone, Copy)]
pub struct SpanRect {
    pub index: usize,
    pub rect: Rect,
}

/// Das Ergebnis des einmaligen Shapings eines Inline-Blocks: fertig platzierte
/// Glyphen + Dekorationen + Span-Trefferflächen. Wird im Nachrichten-Layout
/// gehalten und pro Frame nur noch geblittet (kein erneutes Shaping).
#[derive(Debug, Clone, Default)]
pub struct InlineShaped {
    /// Logische Maße des Blocks.
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<PlacedGlyph>,
    pub decorations: Vec<Decoration>,
    pub span_rects: Vec<SpanRect>,
}

/// Minimales 2D-Zeichnen für die Chat-UI (gefüllte Quads + Text).
pub trait Renderer {
    /// Fenstergröße in **logischen** Pixeln.
    fn logical_size(&self) -> (u32, u32);

    /// HiDPI-Skalierungsfaktor (physische / logische Pixel).
    fn scale_factor(&self) -> f32;

    /// Setzt den aktiven Token-Satz + die Typografie (vom App-Layer beim Start
    /// und bei jeder Erscheinungsbild-Änderung aufgerufen).
    fn set_appearance(&mut self, tokens: Tokens, typo: Typography);

    /// Der aktive Token-Satz. Zeichenstellen kopieren ihn (`let tk = *r.tokens();`)
    /// und lesen daraus, statt eigene Farbkonstanten zu halten.
    fn tokens(&self) -> &Tokens;

    /// Die aktive Typografie (Familie + abgeleitete Textgrößen).
    fn typography(&self) -> &Typography;

    /// Setzt die aktive Schriftfamilie (invalidiert die Text-Caches).
    fn set_font(&mut self, family: FontChoice);

    /// Gesamten Framebuffer mit einer Farbe löschen.
    fn clear(&mut self, color: Color);

    /// Ein gefülltes Rechteck zeichnen (logische Koordinaten).
    fn fill_rect(&mut self, rect: Rect, color: Color);

    /// Ein gefülltes Rechteck mit abgerundeten Ecken (Radius in logischen px).
    /// Default: scharfkantig (für Backends ohne Eckenmaske).
    fn fill_round_rect(&mut self, rect: Rect, _radius: f32, color: Color) {
        self.fill_rect(rect, color);
    }

    /// Füllt ein Rechteck mit einer [`Fill`] (solide oder Verlauf). Default fällt
    /// auf eine solide Füllung der Repräsentativfarbe zurück (Backends ohne
    /// Verlaufsunterstützung).
    fn fill(&mut self, rect: Rect, fill: &Fill) {
        self.fill_rect(rect, fill.base());
    }

    /// Wie [`Renderer::fill`], aber mit abgerundeten Ecken.
    fn fill_round(&mut self, rect: Rect, radius: f32, fill: &Fill) {
        self.fill_round_rect(rect, radius, fill.base());
    }

    /// Zeichnen auf ein Rechteck begrenzen (logische Koordinaten) bzw. mit
    /// `None` die Begrenzung aufheben.
    fn set_clip(&mut self, rect: Option<Rect>);

    /// Text an Position `pos` (logische px, linke obere Ecke der Zeilenbox)
    /// zeichnen. `max_width` begrenzt optional die Breite (Umbruch).
    fn draw_text(
        &mut self,
        text: &str,
        pos: (f32, f32),
        size: f32,
        color: Color,
        max_width: Option<f32>,
    );

    /// Misst die logische Breite/Höhe, die `text` einnehmen würde.
    fn measure_text(&mut self, text: &str, size: f32, max_width: Option<f32>) -> (f32, f32);

    /// Shapet und layoutet eine Folge gestylter Inline-Spans (mit Umbruch bei
    /// `max_width`) **einmalig** zu fertig platzierten Glyphen + Dekorationen.
    /// Das Ergebnis wird vom Aufrufer gehalten und pro Frame nur geblittet.
    fn shape_inline(
        &mut self,
        spans: &[InlineSpan],
        size: f32,
        max_width: Option<f32>,
    ) -> InlineShaped;

    /// Zeichnet ein zuvor mit [`Renderer::shape_inline`] erzeugtes Layout an
    /// `origin` (logische px, linke obere Ecke). `default_color` gilt für Glyphen
    /// ohne eigene Farbe.
    fn draw_shaped(&mut self, shaped: &InlineShaped, origin: (f32, f32), default_color: Color);

    /// Zeichnet ein Lucide-[`Icon`] in `color`, zentriert in `rect` (logische px).
    fn draw_icon(&mut self, icon: Icon, rect: Rect, color: Color);

    /// Logische Zeilenhöhe für eine Schriftgröße.
    fn line_height(&self, size: f32) -> f32;

    /// Globaler Opacity-Faktor (0..1), der auf **alle** folgenden Zeichen-
    /// operationen multiplikativ wirkt, bis er erneut gesetzt wird. Dient zum
    /// einheitlichen Aus-/Einblenden ganzer Element-Gruppen (z. B. eine noch
    /// nicht bestätigte Nachricht). Default ist ein No-op (immer voll deckend).
    fn set_opacity(&mut self, _opacity: f32) {}

    /// Setzt die gewünschte Mauszeiger-Form (z. B. Resize-Pfeil über einem
    /// Zieh-Griff). Default ist ein No-op für Backends ohne Cursor-Steuerung.
    fn set_cursor(&mut self, _cursor: Cursor) {}

    /// Bevorzugt das Betriebssystem ein dunkles Theme? `None`, wenn unbekannt
    /// oder vom Backend nicht ermittelbar (dann wählt der Aufrufer einen
    /// Default). Grundlage des Farbmodus „System".
    fn system_prefers_dark(&self) -> Option<bool> {
        None
    }

    /// Legt Text in die System-Zwischenablage (z. B. Copy-Button). Default no-op.
    fn set_clipboard(&mut self, _text: &str) {}

    /// Lädt ein RGBA-Frame (`width`×`height`, tight gepackt) als Textur hoch und
    /// zeichnet es seitenverhältnis-erhaltend (Letterbox) in `rect`. `key`
    /// identifiziert den Track für Textur-Wiederverwendung, `generation` vermeidet
    /// redundante Uploads desselben Frames. Default no-op (Backends ohne Video).
    fn draw_video_frame(
        &mut self,
        _key: u64,
        _generation: u64,
        _rect: Rect,
        _width: u32,
        _height: u32,
        _rgba: &[u8],
    ) {
    }

    /// Spielt den Anruf-Klingelton im Loop (`on = true`) bzw. stoppt ihn
    /// (`on = false`). Default no-op für Backends ohne Audio.
    fn play_ringtone(&mut self, _on: bool) {}

    /// Den gezeichneten Frame anzeigen.
    fn present(&mut self);
}
