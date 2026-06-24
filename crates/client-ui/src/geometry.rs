//! Einfache Geometrie- und Farbtypen für die UI-Schicht.
//!
//! Koordinaten sind **logische** Pixel (geräteunabhängig). Das Renderer-Backend
//! skaliert sie auf physische Pixel (HiDPI).

/// RGBA-Farbe (sRGB, 8 Bit pro Kanal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Lineare Interpolation zweier Farben (inkl. Alpha) für `t ∈ [0,1]`.
    /// Grundlage für Verläufe und das Ableiten von Token-Tönen (heller/dunkler).
    #[must_use]
    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
        Self {
            r: mix(a.r, b.r),
            g: mix(a.g, b.g),
            b: mix(a.b, b.b),
            a: mix(a.a, b.a),
        }
    }

    /// Heller (`amount > 0`, Richtung Weiß) bzw. dunkler (`amount < 0`, Richtung
    /// Schwarz) — `amount ∈ [-1,1]`. Alpha bleibt erhalten.
    #[must_use]
    pub fn shade(self, amount: f32) -> Self {
        let target = if amount >= 0.0 {
            Color::rgba(255, 255, 255, self.a)
        } else {
            Color::rgba(0, 0, 0, self.a)
        };
        Color::lerp(self, target, amount.abs())
    }
}

/// Eine Flächenfüllung: entweder eine einzelne Farbe oder ein linearer Verlauf.
///
/// Nur die wenigen **Akzent**-Tokens dürfen ein Verlauf sein (Senden-Button,
/// aktiver Server-Button, Auswahl-Swatch); alle übrigen Flächen sind solide.
/// Das Backend rendert [`Fill::Linear`] über `SDL_RenderGeometry`; Backends ohne
/// Verlaufsunterstützung fallen über die Default-Trait-Methoden auf [`Fill::base`]
/// zurück.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    /// Einfarbige Füllung.
    Solid(Color),
    /// Linearer Verlauf `a → b`. `angle_deg`: 0° = links→rechts, 90° = oben→unten.
    Linear { a: Color, b: Color, angle_deg: f32 },
}

impl Fill {
    #[must_use]
    pub const fn solid(c: Color) -> Self {
        Fill::Solid(c)
    }

    #[must_use]
    pub const fn linear(a: Color, b: Color, angle_deg: f32) -> Self {
        Fill::Linear { a, b, angle_deg }
    }

    /// Repräsentativfarbe (erster Stützpunkt bzw. die solide Farbe) — für Ränder,
    /// dünne Akzentlinien, Text-Ableitungen und den Solid-Fallback.
    #[must_use]
    pub fn base(&self) -> Color {
        match self {
            Fill::Solid(c) => *c,
            Fill::Linear { a, .. } => *a,
        }
    }

    /// Mittelfarbe (für solide Hintergrund-Silhouetten unter einem Verlauf).
    #[must_use]
    pub fn mid(&self) -> Color {
        match self {
            Fill::Solid(c) => *c,
            Fill::Linear { a, b, .. } => Color::lerp(*a, *b, 0.5),
        }
    }

    /// Setzt den Alpha-Kanal beider Stützfarben.
    #[must_use]
    pub fn with_alpha(self, alpha: u8) -> Self {
        match self {
            Fill::Solid(c) => Fill::Solid(Color { a: alpha, ..c }),
            Fill::Linear { a, b, angle_deg } => Fill::Linear {
                a: Color { a: alpha, ..a },
                b: Color { a: alpha, ..b },
                angle_deg,
            },
        }
    }
}

impl From<Color> for Fill {
    fn from(c: Color) -> Self {
        Fill::Solid(c)
    }
}

/// Achsenparalleles Rechteck in logischen Pixeln.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[must_use]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}
