//! Glyph-Atlas: eine einzige SDL3-Textur, in die rasterisierte Glyphen gepackt
//! werden. Die Rasterisierung (der teure Teil) wird pro [`CacheKey`] genau
//! einmal durchgeführt; das Zeichnen ist danach nur noch ein texturiertes Quad.
//!
//! Pixelformat ist `ABGR8888` — auf little-endian (Desktop/Mobile-Targets) ist
//! die Speicher-Byte-Reihenfolge damit R,G,B,A (entspricht `SDL_PIXELFORMAT_RGBA32`),
//! sodass cosmic-text/swash-Daten ohne Swizzling passen.

use std::collections::HashMap;

use cosmic_text::{CacheKey, FontSystem, SwashCache, SwashContent};
use etagere::{size2, AtlasAllocator};
use sdl3::pixels::{PixelFormat, PixelFormatEnum};
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Texture, TextureCreator};
use sdl3::video::WindowContext;

const ATLAS_SIZE: u32 = 2048;
/// 1px Rand zwischen Glyphen gegen Sampling-Bleeding.
const PAD: i32 = 1;

/// Position und Metrik eines gecachten Glyphen im Atlas (alles in physischen px).
#[derive(Debug, Clone, Copy)]
pub struct GlyphEntry {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// Linker Versatz der Bitmap zur Pen-Position (swash `placement.left`).
    pub left: i32,
    /// Oberkante der Bitmap über der Baseline (swash `placement.top`).
    pub top: i32,
    /// `true` für Farb-Glyphen (Emoji) → kein Tinting.
    pub is_color: bool,
}

impl GlyphEntry {
    const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        is_color: false,
    };

    /// Leer = nichts zu zeichnen (z. B. Leerzeichen).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
}

pub struct GlyphAtlas<'tc> {
    texture: Texture<'tc>,
    allocator: AtlasAllocator,
    glyphs: HashMap<CacheKey, GlyphEntry>,
    full_warned: bool,
}

impl<'tc> GlyphAtlas<'tc> {
    pub fn new(creator: &'tc TextureCreator<WindowContext>) -> Result<Self, String> {
        let format: PixelFormat = PixelFormatEnum::ABGR8888.into();
        let mut texture = creator
            .create_texture_streaming(format, ATLAS_SIZE, ATLAS_SIZE)
            .map_err(|e| e.to_string())?;
        texture.set_blend_mode(BlendMode::Blend);
        Ok(Self {
            texture,
            allocator: AtlasAllocator::new(size2(ATLAS_SIZE as i32, ATLAS_SIZE as i32)),
            glyphs: HashMap::new(),
            full_warned: false,
        })
    }

    pub fn texture(&self) -> &Texture<'tc> {
        &self.texture
    }

    pub fn texture_mut(&mut self) -> &mut Texture<'tc> {
        &mut self.texture
    }

    /// Leert den Atlas (Eintrags-Map + Belegung). Der Texturinhalt bleibt stehen,
    /// wird aber von neu allozierten Glyphen überschrieben. Wird beim Wechsel der
    /// Schriftfamilie aufgerufen, damit veralteter Glyph-Speicher freigegeben wird.
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.allocator = AtlasAllocator::new(size2(ATLAS_SIZE as i32, ATLAS_SIZE as i32));
        self.full_warned = false;
    }

    /// Liefert den Atlas-Eintrag für einen Glyphen, rasterisiert ihn bei Bedarf
    /// und lädt ihn in die Textur hoch.
    pub fn get_or_insert(
        &mut self,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        key: CacheKey,
    ) -> GlyphEntry {
        if let Some(entry) = self.glyphs.get(&key) {
            return *entry;
        }
        let entry = self.rasterize(font_system, swash, key);
        self.glyphs.insert(key, entry);
        entry
    }

    fn rasterize(
        &mut self,
        font_system: &mut FontSystem,
        swash: &mut SwashCache,
        key: CacheKey,
    ) -> GlyphEntry {
        let image = match swash.get_image(font_system, key) {
            Some(image) => image,
            None => return GlyphEntry::EMPTY,
        };

        let w = image.placement.width;
        let h = image.placement.height;
        if w == 0 || h == 0 {
            return GlyphEntry::EMPTY;
        }

        let is_color = matches!(image.content, SwashContent::Color);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        match image.content {
            SwashContent::Mask => {
                // Ein Byte Deckung pro Pixel → weißes Pixel, Deckung in Alpha.
                for (i, coverage) in image.data.iter().enumerate() {
                    let o = i * 4;
                    rgba[o] = 255;
                    rgba[o + 1] = 255;
                    rgba[o + 2] = 255;
                    rgba[o + 3] = *coverage;
                }
            }
            SwashContent::Color => {
                let n = (w * h * 4) as usize;
                rgba[..n].copy_from_slice(&image.data[..n]);
            }
            SwashContent::SubpixelMask => {
                // Selten; für M1 nicht unterstützt.
                return GlyphEntry::EMPTY;
            }
        }
        let left = image.placement.left;
        let top = image.placement.top;
        // Ab hier wird `image` (Borrow von `swash`) nicht mehr gebraucht.

        let alloc = match self
            .allocator
            .allocate(size2(w as i32 + PAD, h as i32 + PAD))
        {
            Some(alloc) => alloc,
            None => {
                if !self.full_warned {
                    tracing::warn!("Glyph-Atlas voll — weitere Glyphen werden nicht gerendert");
                    self.full_warned = true;
                }
                return GlyphEntry::EMPTY;
            }
        };
        let ax = alloc.rectangle.min.x;
        let ay = alloc.rectangle.min.y;

        if let Err(err) = self
            .texture
            .update(Rect::new(ax, ay, w, h), &rgba, (w * 4) as usize)
        {
            tracing::error!(%err, "Atlas-Texturupdate fehlgeschlagen");
            return GlyphEntry::EMPTY;
        }

        GlyphEntry {
            x: ax as u32,
            y: ay as u32,
            w,
            h,
            left,
            top,
            is_color,
        }
    }
}
