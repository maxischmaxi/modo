//! Text-Stack: cosmic-text (Shaping/Layout/Emoji/Font-Fallback) + Glyph-Atlas.
//!
//! Shaping-Ergebnisse werden pro (Text, physische Größe, Umbruchbreite) gecacht,
//! die Glyph-Rasterisierung im [`atlas::GlyphAtlas`]. Damit kostet eine bereits
//! gesehene Zeile pro Frame nur noch das Zeichnen texturierter Quads.
//!
//! Alle Maße hier sind **physische** Pixel: Es wird bei `size * scale` geshaped,
//! damit Glyphen auf HiDPI scharf sind.

mod atlas;

use std::collections::HashMap;

use cosmic_text::{Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache};
use sdl3::render::{Texture, TextureCreator};
use sdl3::video::WindowContext;

pub use atlas::GlyphEntry;

use crate::theme::FontChoice;

/// Zeilenhöhe als Vielfaches der Schriftgröße.
pub const LINE_HEIGHT_FACTOR: f32 = 1.3;

/// Undurchsichtiger Schlüssel eines gerasterten Glyphen (kapselt den
/// cosmic-text-`CacheKey`, damit die Renderer-Schnittstelle cosmic-text nicht
/// breitflächig durchreicht).
#[derive(Debug, Clone, Copy)]
pub struct GlyphKey(pub CacheKey);

/// Ein platzierter Glyph relativ zum Zeilenursprung (physische px).
#[derive(Debug, Clone, Copy)]
pub struct ShapedGlyph {
    pub cache_key: CacheKey,
    pub base_x: i32,
    pub base_y: i32,
}

/// Ein platzierter Glyph aus dem Rich-Shaping inkl. Span-Zuordnung und
/// Dekorationsgeometrie (alles physische px relativ zum Block-Ursprung).
#[derive(Debug, Clone, Copy)]
pub struct RawGlyph {
    pub cache_key: CacheKey,
    pub base_x: i32,
    pub base_y: i32,
    /// Span-Index (aus `Attrs::metadata`).
    pub metadata: usize,
    /// X-Anfang und Breite des Glyphen in der Zeile (für Dekorationen/Treffer).
    pub gx: f32,
    pub gw: f32,
    /// Oberkante und Höhe der Zeile.
    pub line_top: f32,
    pub line_height: f32,
    /// Baseline (y) der Zeile.
    pub baseline: f32,
}

/// Ergebnis des Rich-Shapings (physische px).
#[derive(Debug, Clone, Default)]
pub struct ShapedRich {
    pub glyphs: Vec<RawGlyph>,
    pub width: f32,
    pub height: f32,
}

/// Ergebnis des Shapings einer Zeile.
#[derive(Debug, Clone)]
pub struct ShapedLine {
    pub glyphs: Vec<ShapedGlyph>,
    /// Breite/Höhe in physischen px.
    pub width: f32,
    pub height: f32,
}

#[derive(PartialEq, Eq, Hash)]
struct ShapeKey {
    text: String,
    size_bits: u32,
    wrap_bits: Option<u32>,
}

/// Hält FontSystem, SwashCache, Atlas und den Shaping-Cache.
pub struct TextRenderer<'tc> {
    font_system: FontSystem,
    swash: SwashCache,
    atlas: atlas::GlyphAtlas<'tc>,
    cache: HashMap<ShapeKey, ShapedLine>,
    /// Familienname der geladenen Lucide-Icon-Font (für [`Self::shape_icon`]).
    icon_family: Option<String>,
    /// Shaping-Cache für Icons, keyed nach (Codepoint, physische Größe).
    icon_cache: HashMap<(u32, u32), ShapedLine>,
    /// Aktive UI-Schriftfamilie (vom Settings-Dialog umschaltbar).
    active_family: FontChoice,
}

impl<'tc> TextRenderer<'tc> {
    pub fn new(creator: &'tc TextureCreator<WindowContext>) -> Result<Self, String> {
        let mut font_system = FontSystem::new();
        let icon_family = load_icon_font(&mut font_system);
        Ok(Self {
            font_system,
            swash: SwashCache::new(),
            atlas: atlas::GlyphAtlas::new(creator)?,
            cache: HashMap::new(),
            icon_family,
            icon_cache: HashMap::new(),
            active_family: FontChoice::System,
        })
    }

    /// Die aktive UI-Schriftfamilie.
    #[must_use]
    pub fn active_family(&self) -> FontChoice {
        self.active_family
    }

    /// `Attrs` mit der aktiven Familie (Basis für [`Self::shape`] und als Default
    /// für das Rich-Shaping).
    fn base_attrs(&self) -> Attrs<'static> {
        Attrs::new().family(self.active_family.family())
    }

    /// Wechselt die UI-Schriftfamilie und invalidiert die Caches: Der Shaping-Cache
    /// ist familien-agnostisch gekeyt (nur Text/Größe), deshalb **muss** er bei
    /// Familienwechsel geleert werden; der Glyph-Atlas wird ebenfalls geleert
    /// (alte Glyphen werden bei Bedarf neu gerastert). Größenwechsel braucht das
    /// nicht (Größe ist Teil des Cache-Schlüssels).
    pub fn set_font(&mut self, family: FontChoice) {
        if self.active_family == family {
            return;
        }
        self.active_family = family;
        self.cache.clear();
        self.atlas.clear();
    }

    /// Shapet ein einzelnes Icon-Zeichen mit der Lucide-Font. Gecacht pro
    /// (Codepoint, physische Größe).
    pub fn shape_icon(&mut self, ch: char, phys_size: f32) -> ShapedLine {
        let key = (ch as u32, phys_size.to_bits());
        if let Some(shaped) = self.icon_cache.get(&key) {
            return shaped.clone();
        }
        let metrics = Metrics::new(phys_size, phys_size * LINE_HEIGHT_FACTOR);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(&mut self.font_system, None, None);
        let attrs = match &self.icon_family {
            Some(fam) => Attrs::new().family(Family::Name(fam.as_str())),
            None => Attrs::new(),
        };
        let text = ch.to_string();
        buffer.set_text(&mut self.font_system, &text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut glyphs = Vec::new();
        let mut width = 0.0f32;
        let mut height = 0.0f32;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            let line_y = run.line_y.round() as i32;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, 0.0), 1.0);
                glyphs.push(ShapedGlyph {
                    cache_key: physical.cache_key,
                    base_x: physical.x,
                    base_y: line_y + physical.y,
                });
            }
        }
        let shaped = ShapedLine {
            glyphs,
            width,
            height,
        };
        self.icon_cache.insert(key, shaped.clone());
        shaped
    }

    /// Shapet eine Zeile bei physischer Größe `phys_size` (Umbruch optional).
    pub fn shape(&mut self, text: &str, phys_size: f32, phys_wrap: Option<f32>) -> ShapedLine {
        let key = ShapeKey {
            text: text.to_owned(),
            size_bits: phys_size.to_bits(),
            wrap_bits: phys_wrap.map(f32::to_bits),
        };
        if let Some(shaped) = self.cache.get(&key) {
            return shaped.clone();
        }

        let metrics = Metrics::new(phys_size, phys_size * LINE_HEIGHT_FACTOR);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(&mut self.font_system, phys_wrap, None);
        let attrs = self.base_attrs();
        buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut glyphs = Vec::new();
        let mut width = 0.0f32;
        let mut height = 0.0f32;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            let line_y = run.line_y.round() as i32;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, 0.0), 1.0);
                glyphs.push(ShapedGlyph {
                    cache_key: physical.cache_key,
                    base_x: physical.x,
                    base_y: line_y + physical.y,
                });
            }
        }

        let shaped = ShapedLine {
            glyphs,
            width,
            height,
        };
        self.cache.insert(key, shaped.clone());
        shaped
    }

    /// Shapet mehrere gestylte Spans als **einen** umbrechbaren Block. `spans`
    /// liefert je Stück Text + cosmic-`Attrs` (Familie/Gewicht/Stil + `metadata`
    /// = Span-Index). Nicht gecacht — der Aufrufer shapet einmalig und hält das
    /// Ergebnis.
    pub fn shape_rich(
        &mut self,
        spans: &[(&str, Attrs)],
        phys_size: f32,
        phys_wrap: Option<f32>,
    ) -> ShapedRich {
        let metrics = Metrics::new(phys_size, phys_size * LINE_HEIGHT_FACTOR);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(&mut self.font_system, phys_wrap, None);
        let default = self.base_attrs();
        buffer.set_rich_text(
            &mut self.font_system,
            spans.iter().map(|(t, a)| (*t, a.clone())),
            &default,
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut glyphs = Vec::new();
        let mut width = 0.0f32;
        let mut height = 0.0f32;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            let line_y = run.line_y.round() as i32;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, 0.0), 1.0);
                glyphs.push(RawGlyph {
                    cache_key: physical.cache_key,
                    base_x: physical.x,
                    base_y: line_y + physical.y,
                    metadata: glyph.metadata,
                    gx: glyph.x,
                    gw: glyph.w,
                    line_top: run.line_top,
                    line_height: run.line_height,
                    baseline: run.line_y,
                });
            }
        }
        ShapedRich {
            glyphs,
            width,
            height,
        }
    }

    /// Stellt sicher, dass ein Glyph im Atlas liegt, und gibt seinen Eintrag zurück.
    pub fn ensure_glyph(&mut self, key: CacheKey) -> GlyphEntry {
        self.atlas
            .get_or_insert(&mut self.font_system, &mut self.swash, key)
    }

    pub fn atlas_texture(&self) -> &Texture<'tc> {
        self.atlas.texture()
    }

    pub fn atlas_texture_mut(&mut self) -> &mut Texture<'tc> {
        self.atlas.texture_mut()
    }
}

/// Lädt die eingebettete Lucide-Icon-Font in das `FontSystem` und liefert ihren
/// Familiennamen (für die spätere Auswahl per `Family::Name`).
fn load_icon_font(font_system: &mut FontSystem) -> Option<String> {
    let before = font_system.db().len();
    font_system
        .db_mut()
        .load_font_data(crate::icons::LUCIDE_TTF.to_vec());
    let family = font_system
        .db()
        .faces()
        .nth(before)
        .and_then(|face| face.families.first().map(|(name, _)| name.clone()));
    if family.is_none() {
        tracing::warn!("Lucide-Icon-Font konnte nicht geladen werden");
    }
    family
}
