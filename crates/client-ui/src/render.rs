//! Renderer-Abstraktion. Die UI zeichnet ausschließlich gegen den
//! [`Renderer`]-Trait; das konkrete Backend ([`crate::backend::Sdl3Renderer`])
//! ist austauschbar.
//!
//! Koordinaten und Größen sind **logische** Pixel; das Backend rechnet sie über
//! den HiDPI-Skalierungsfaktor auf physische Pixel um.

use crate::geometry::{Color, Rect};

/// Minimales 2D-Zeichnen für die Chat-UI (gefüllte Quads + Text).
pub trait Renderer {
    /// Fenstergröße in **logischen** Pixeln.
    fn logical_size(&self) -> (u32, u32);

    /// HiDPI-Skalierungsfaktor (physische / logische Pixel).
    fn scale_factor(&self) -> f32;

    /// Gesamten Framebuffer mit einer Farbe löschen.
    fn clear(&mut self, color: Color);

    /// Ein gefülltes Rechteck zeichnen (logische Koordinaten).
    fn fill_rect(&mut self, rect: Rect, color: Color);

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

    /// Logische Zeilenhöhe für eine Schriftgröße.
    fn line_height(&self, size: f32) -> f32;

    /// Den gezeichneten Frame anzeigen.
    fn present(&mut self);
}
