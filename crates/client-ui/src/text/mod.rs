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

use cosmic_text::{Attrs, Buffer, CacheKey, FontSystem, Metrics, Shaping, SwashCache};
use sdl3::render::{Texture, TextureCreator};
use sdl3::video::WindowContext;

pub use atlas::GlyphEntry;

/// Zeilenhöhe als Vielfaches der Schriftgröße.
pub const LINE_HEIGHT_FACTOR: f32 = 1.3;

/// Ein platzierter Glyph relativ zum Zeilenursprung (physische px).
#[derive(Debug, Clone, Copy)]
pub struct ShapedGlyph {
    pub cache_key: CacheKey,
    pub base_x: i32,
    pub base_y: i32,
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
}

impl<'tc> TextRenderer<'tc> {
    pub fn new(creator: &'tc TextureCreator<WindowContext>) -> Result<Self, String> {
        Ok(Self {
            font_system: FontSystem::new(),
            swash: SwashCache::new(),
            atlas: atlas::GlyphAtlas::new(creator)?,
            cache: HashMap::new(),
        })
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
        let attrs = Attrs::new();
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
