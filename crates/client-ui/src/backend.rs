//! SDL3-Backend: konkreter [`Renderer`] (inkl. Text über den Glyph-Atlas) und
//! der Fenster-/Event-Loop.

use std::time::{Duration, Instant};

use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::{Cursor as SdlCursor, MouseButton, SystemCursor};
use sdl3::pixels::{Color as SdlColor, FColor, PixelFormat, PixelFormatEnum};
use sdl3::rect::Rect as SdlRect;
use sdl3::render::{
    BlendMode, Canvas, ClippingRect, FPoint, FRect, ScaleMode, Texture, TextureCreator, Vertex,
    VertexIndices,
};
use sdl3::video::{Window, WindowContext};

use cosmic_text::{Attrs, Family, Style, Weight};

use std::collections::HashMap;

use crate::app::{App, FrameInput, Key, KeyPress};
use crate::audio::RingPlayer;
use crate::geometry::{Color, Fill, Rect};
use crate::icons::Icon;
use crate::render::{
    Cursor, DecoKind, Decoration, InlineShaped, InlineSpan, PlacedGlyph, Renderer, SpanRect,
    TextStyle,
};
use crate::text::{GlyphKey, TextRenderer, LINE_HEIGHT_FACTOR};
use crate::theme::{FontChoice, Tokens, Typography};

/// SDL3-gestützter Renderer (HW-beschleunigtes 2D über `SDL_Renderer`).
///
/// Lebenszeit `'tc` bindet den Renderer an den `TextureCreator`, der im
/// [`run`]-Frame lebt — so kann der Glyph-Atlas Texturen halten, ohne dass eine
/// selbstreferenzielle Struktur entsteht.
pub struct Sdl3Renderer<'tc> {
    canvas: Canvas<Window>,
    text: TextRenderer<'tc>,
    /// Physische / logische Pixel; pro Frame aktualisiert.
    scale: f32,
    /// Vorgehaltene System-Cursor (müssen am Leben bleiben, solange aktiv).
    cursor_arrow: Option<SdlCursor>,
    cursor_resize_h: Option<SdlCursor>,
    cursor_hand: Option<SdlCursor>,
    /// Aktuell gesetzte Form — vermeidet redundante SDL-Aufrufe pro Frame.
    current_cursor: Cursor,
    /// Viertelkreis-Alphamaske (oben-links orientiert) für abgerundete Ecken;
    /// wird mit Flips/Tönung an alle vier Ecken geblittet.
    corner_mask: Option<Texture<'tc>>,
    /// Globaler Opacity-Multiplikator (0..1) für alle Zeichenoperationen;
    /// pro Frame auf `1.0` zurückgesetzt (siehe [`Renderer::set_opacity`]).
    opacity: f32,
    /// Aktiver Token-Satz (vom App-Layer gesetzt; siehe [`Renderer::set_appearance`]).
    tokens: Tokens,
    /// Aktive Typografie (Familie + Basisgröße).
    typo: Typography,
    /// `TextureCreator` (geliehen, lebt für die Loop) — für Video-Texturen.
    creator: &'tc TextureCreator<WindowContext>,
    /// Streaming-Texturen je Video-Track (Key = stabile Track-ID).
    video_textures: HashMap<u64, VideoTex<'tc>>,
    /// Klingelton-Player (None, wenn kein Audio-Gerät verfügbar ist).
    ring: Option<RingPlayer>,
}

/// Eine Video-Streaming-Textur samt zuletzt hochgeladenem Frame-Stand.
struct VideoTex<'tc> {
    tex: Texture<'tc>,
    generation: u64,
    w: u32,
    h: u32,
}

/// Kantenlänge der quadratischen Eckenmaske (physische px, wird je Radius
/// herunterskaliert; linear gefiltert → glatte Kanten).
const CORNER_MASK_SIZE: u32 = 64;

/// Baut die Viertelkreis-Alphamaske: undurchsichtig zur unteren rechten Ecke
/// (Innenseite einer oben-links-Ecke), transparent zur oberen linken.
fn build_corner_mask(creator: &TextureCreator<WindowContext>) -> Option<Texture<'_>> {
    let n = CORNER_MASK_SIZE;
    let format: PixelFormat = PixelFormatEnum::ABGR8888.into();
    let mut tex = creator.create_texture_streaming(format, n, n).ok()?;
    tex.set_blend_mode(BlendMode::Blend);
    tex.set_scale_mode(ScaleMode::Linear);

    let nf = n as f32;
    let mut data = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            // Abstand des Pixelmittelpunkts zum Kreismittelpunkt (n, n).
            let dx = nf - x as f32 - 0.5;
            let dy = nf - y as f32 - 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let coverage = (nf - dist).clamp(0.0, 1.0); // 1px-Antialiasing-Band
            let o = ((y * n + x) * 4) as usize;
            data[o] = 255;
            data[o + 1] = 255;
            data[o + 2] = 255;
            data[o + 3] = (coverage * 255.0) as u8;
        }
    }
    tex.update(None, &data, (n * 4) as usize).ok()?;
    Some(tex)
}

/// Wandelt einen UI-[`TextStyle`] in cosmic-text-`Attrs` (mit Span-Index als
/// `metadata`). Farbe/Dekorationen werden nicht über cosmic gezeichnet, sondern
/// vom Aufrufer aus dem Stil aufgelöst. `base_family` ist die aktive UI-Familie;
/// Mono-Spans (Code) erzwingen hingegen Monospace.
fn attrs_for(style: &TextStyle, idx: usize, base_family: Family<'static>) -> Attrs<'static> {
    let family = if style.mono {
        Family::Monospace
    } else {
        base_family
    };
    let mut a = Attrs::new().metadata(idx).family(family);
    if style.bold {
        a = a.weight(Weight::BOLD);
    }
    if style.italic {
        a = a.style(Style::Italic);
    }
    a
}

fn to_sdl_color(c: Color) -> SdlColor {
    SdlColor::RGBA(c.r, c.g, c.b, c.a)
}

/// Bildet SDL-Keycodes auf die Editier-/Navigationstasten des Toolkits ab.
fn map_keycode(kc: Keycode) -> Option<Key> {
    Some(match kc {
        Keycode::Return => Key::Enter,
        Keycode::Space => Key::Space,
        Keycode::Backspace => Key::Backspace,
        Keycode::Delete => Key::Delete,
        Keycode::Left => Key::Left,
        Keycode::Right => Key::Right,
        Keycode::Up => Key::Up,
        Keycode::Down => Key::Down,
        Keycode::Home => Key::Home,
        Keycode::End => Key::End,
        Keycode::Tab => Key::Tab,
        Keycode::Escape => Key::Escape,
        _ => return None,
    })
}

/// Liest das Clipboard für eine Paste-Aktion und liefert **modo-Markup**.
///
/// Bevorzugt wird die `text/html`-Variante (echter Rich-Text aus Browsern,
/// Office-Suites, Slack …) und nach modo-Markup übersetzt; sonst der Klartext
/// (der selbst Markdown enthalten darf und unverändert übernommen wird).
fn read_clipboard_markup(video: &sdl3::VideoSubsystem) -> Option<String> {
    if let Some(html) = read_clipboard_mime("text/html") {
        let html = strip_cf_html(&html);
        if !html.trim().is_empty() {
            let md = modo_markup::html_to_markup(&html);
            if !md.trim().is_empty() {
                return Some(md);
            }
        }
    }
    video
        .clipboard()
        .clipboard_text()
        .ok()
        .filter(|s| !s.is_empty())
}

/// Liest rohe Clipboard-Daten eines MIME-Typs über das SDL3-FFI (die sichere
/// Rust-Hülle bietet nur `text/plain`). Gibt den Inhalt als UTF-8-String zurück.
fn read_clipboard_mime(mime: &str) -> Option<String> {
    use std::ffi::CString;
    let c_mime = CString::new(mime).ok()?;
    // SAFETY: gültiger NUL-terminierter MIME-String; SDL gibt einen mit `SDL_free`
    // freizugebenden Puffer und dessen Länge zurück.
    unsafe {
        if !sdl3::sys::clipboard::SDL_HasClipboardData(c_mime.as_ptr()) {
            return None;
        }
        let mut size: usize = 0;
        let ptr = sdl3::sys::clipboard::SDL_GetClipboardData(c_mime.as_ptr(), &mut size);
        if ptr.is_null() || size == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size);
        let text = String::from_utf8_lossy(bytes).into_owned();
        sdl3::sys::stdinc::SDL_free(ptr);
        Some(text)
    }
}

/// Entfernt den Windows-`CF_HTML`-Kopf (`Version:…StartHTML:…`), falls vorhanden,
/// und schneidet auf das Fragment zwischen `StartFragment`/`EndFragment` zu.
fn strip_cf_html(html: &str) -> String {
    let body = if let (Some(s), Some(e)) = (
        html.find("<!--StartFragment-->"),
        html.find("<!--EndFragment-->"),
    ) {
        let s = s + "<!--StartFragment-->".len();
        if s <= e {
            &html[s..e]
        } else {
            html
        }
    } else if html.starts_with("Version:") {
        // Kein Fragment-Marker: ab dem ersten Tag lesen.
        html.find('<').map_or(html, |p| &html[p..])
    } else {
        html
    };
    body.to_string()
}

impl<'tc> Sdl3Renderer<'tc> {
    fn new(
        canvas: Canvas<Window>,
        creator: &'tc TextureCreator<WindowContext>,
        audio: Option<sdl3::AudioSubsystem>,
    ) -> Result<Self, String> {
        let text = TextRenderer::new(creator)?;
        let mut me = Self {
            canvas,
            text,
            scale: 1.0,
            // Fehlschläge sind unkritisch: dann bleibt der OS-Default-Cursor.
            cursor_arrow: SdlCursor::from_system(SystemCursor::Arrow).ok(),
            cursor_resize_h: SdlCursor::from_system(SystemCursor::SizeWE).ok(),
            cursor_hand: SdlCursor::from_system(SystemCursor::Hand).ok(),
            current_cursor: Cursor::Arrow,
            corner_mask: build_corner_mask(creator),
            opacity: 1.0,
            tokens: Tokens::default(),
            typo: Typography::default(),
            creator,
            video_textures: HashMap::new(),
            ring: audio.and_then(RingPlayer::new),
        };
        me.update_scale();
        Ok(me)
    }

    /// Rendert einen linearen Verlauf in `rect` (logische px) über zwei mit
    /// Vertexfarben aufgespannte Dreiecke. Die Eckfarben ergeben sich aus der
    /// Projektion jeder Ecke auf die Verlaufsachse `angle_deg`.
    fn fill_gradient(&mut self, rect: Rect, a: Color, b: Color, angle_deg: f32) {
        let s = self.scale;
        let rad = angle_deg.to_radians();
        let (dx, dy) = (rad.cos(), rad.sin());
        // Projektionsbereich der vier Ecken auf die Achse, normiert auf [0,1].
        let corners = [
            (rect.x, rect.y),
            (rect.x + rect.w, rect.y),
            (rect.x + rect.w, rect.y + rect.h),
            (rect.x, rect.y + rect.h),
        ];
        let projs: [f32; 4] = corners.map(|(cx, cy)| cx * dx + cy * dy);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in projs {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let span = (hi - lo).max(0.0001);
        let fcolor = |t: f32| {
            let c = self.tinted(Color::lerp(a, b, t));
            FColor::RGBA(
                c.r as f32 / 255.0,
                c.g as f32 / 255.0,
                c.b as f32 / 255.0,
                c.a as f32 / 255.0,
            )
        };
        let verts: Vec<Vertex> = corners
            .iter()
            .zip(projs.iter())
            .map(|(&(cx, cy), &p)| Vertex {
                position: FPoint::new(cx * s, cy * s),
                color: fcolor((p - lo) / span),
                tex_coord: FPoint::new(0.0, 0.0),
            })
            .collect();
        let idx: [u16; 6] = [0, 1, 2, 0, 2, 3];
        if self
            .canvas
            .render_geometry(&verts, None, VertexIndices::U16(&idx))
            .is_err()
        {
            // Fallback: solide Füllung der Repräsentativfarbe.
            self.fill_rect(rect, a);
        }
    }

    /// Skaliert einen Alpha-Wert mit dem aktuellen globalen Opacity-Multiplikator.
    #[inline]
    fn alpha(&self, a: u8) -> u8 {
        (a as f32 * self.opacity).round().clamp(0.0, 255.0) as u8
    }

    /// Wendet den Opacity-Multiplikator auf den Alpha-Kanal einer Farbe an.
    #[inline]
    fn tinted(&self, c: Color) -> Color {
        Color { a: self.alpha(c.a), ..c }
    }

    /// Aktualisiert den HiDPI-Faktor aus aktueller Fenster-/Drawable-Größe.
    fn update_scale(&mut self) {
        let (lw, _) = self.canvas.window().size();
        let (pw, _) = self.canvas.output_size().unwrap_or((lw, 0));
        self.scale = if lw > 0 {
            (pw as f32 / lw as f32).max(0.5)
        } else {
            1.0
        };
    }
}

impl Renderer for Sdl3Renderer<'_> {
    fn logical_size(&self) -> (u32, u32) {
        self.canvas.window().size()
    }

    fn scale_factor(&self) -> f32 {
        self.scale
    }

    fn set_appearance(&mut self, tokens: Tokens, typo: Typography) {
        self.tokens = tokens;
        self.typo = typo;
    }

    fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    fn typography(&self) -> &Typography {
        &self.typo
    }

    fn set_font(&mut self, family: FontChoice) {
        self.text.set_font(family);
    }

    fn clear(&mut self, color: Color) {
        self.canvas.set_draw_color(to_sdl_color(color));
        self.canvas.clear();
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        let s = self.scale;
        let color = self.tinted(color);
        self.canvas.set_draw_color(to_sdl_color(color));
        let _ = self
            .canvas
            .fill_rect(FRect::new(rect.x * s, rect.y * s, rect.w * s, rect.h * s));
    }

    fn fill_round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if r < 1.0 || self.corner_mask.is_none() {
            self.fill_rect(rect, color);
            return;
        }
        // Mitte + Seitenstreifen (logisch; das Backend skaliert selbst).
        self.fill_rect(Rect::new(rect.x + r, rect.y, rect.w - 2.0 * r, rect.h), color);
        self.fill_rect(Rect::new(rect.x, rect.y + r, r, rect.h - 2.0 * r), color);
        self.fill_rect(
            Rect::new(rect.x + rect.w - r, rect.y + r, r, rect.h - 2.0 * r),
            color,
        );

        // Vier Ecken aus der getönten Maske (physische Koordinaten).
        let s = self.scale;
        let (rx, ry) = (rect.x * s, rect.y * s);
        let (wph, hph, rph) = (rect.w * s, rect.h * s, r * s);
        let mask_a = self.alpha(color.a);
        if let Some(mask) = self.corner_mask.as_mut() {
            mask.set_color_mod(color.r, color.g, color.b);
            mask.set_alpha_mod(mask_a);
        }
        let corners = [
            (rx, ry, false, false),
            (rx + wph - rph, ry, true, false),
            (rx, ry + hph - rph, false, true),
            (rx + wph - rph, ry + hph - rph, true, true),
        ];
        if let Some(mask) = self.corner_mask.as_ref() {
            for (cx, cy, flip_h, flip_v) in corners {
                let dst = FRect::new(cx, cy, rph, rph);
                let _ = self.canvas.copy_ex(
                    mask,
                    None::<FRect>,
                    Some(dst),
                    0.0,
                    None::<FPoint>,
                    flip_h,
                    flip_v,
                );
            }
        }
    }

    fn fill(&mut self, rect: Rect, fill: &Fill) {
        match fill {
            Fill::Solid(c) => self.fill_rect(rect, *c),
            Fill::Linear { a, b, angle_deg } => self.fill_gradient(rect, *a, *b, *angle_deg),
        }
    }

    fn fill_round(&mut self, rect: Rect, radius: f32, fill: &Fill) {
        match fill {
            Fill::Solid(c) => self.fill_round_rect(rect, radius, *c),
            Fill::Linear { a, b, angle_deg } => {
                let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
                // Abgerundete Silhouette in der Mittelfarbe, darüber der Verlauf
                // um den Radius eingerückt — die schmalen Randbänder (~Radius)
                // bleiben in der Mittelfarbe und fügen sich nahtlos ein.
                self.fill_round_rect(rect, radius, Color::lerp(*a, *b, 0.5));
                let inner = Rect::new(
                    rect.x + r,
                    rect.y + r,
                    (rect.w - 2.0 * r).max(0.0),
                    (rect.h - 2.0 * r).max(0.0),
                );
                if inner.w > 0.0 && inner.h > 0.0 {
                    self.fill_gradient(inner, *a, *b, *angle_deg);
                }
            }
        }
    }

    fn set_clip(&mut self, rect: Option<Rect>) {
        let s = self.scale;
        let clip = match rect {
            Some(r) => ClippingRect::Some(SdlRect::new(
                (r.x * s) as i32,
                (r.y * s) as i32,
                (r.w * s).max(0.0) as u32,
                (r.h * s).max(0.0) as u32,
            )),
            None => ClippingRect::None,
        };
        self.canvas.set_clip_rect(clip);
    }

    fn draw_text(
        &mut self,
        text: &str,
        pos: (f32, f32),
        size: f32,
        color: Color,
        max_width: Option<f32>,
    ) {
        let s = self.scale;
        let shaped = self.text.shape(text, size * s, max_width.map(|w| w * s));
        let pen_x = (pos.0 * s).round() as i32;
        let pen_y = (pos.1 * s).round() as i32;

        for glyph in &shaped.glyphs {
            let entry = self.text.ensure_glyph(glyph.cache_key);
            if entry.is_empty() {
                continue;
            }
            let src = FRect::new(
                entry.x as f32,
                entry.y as f32,
                entry.w as f32,
                entry.h as f32,
            );
            let dst = FRect::new(
                (pen_x + glyph.base_x + entry.left) as f32,
                (pen_y + glyph.base_y - entry.top) as f32,
                entry.w as f32,
                entry.h as f32,
            );

            let a = self.alpha(color.a);
            {
                let tex = self.text.atlas_texture_mut();
                if entry.is_color {
                    tex.set_color_mod(255, 255, 255);
                } else {
                    tex.set_color_mod(color.r, color.g, color.b);
                }
                tex.set_alpha_mod(a);
            }
            let _ = self.canvas.copy(self.text.atlas_texture(), src, dst);
        }
    }

    fn measure_text(&mut self, text: &str, size: f32, max_width: Option<f32>) -> (f32, f32) {
        let s = self.scale;
        let shaped = self.text.shape(text, size * s, max_width.map(|w| w * s));
        (shaped.width / s, shaped.height / s)
    }

    fn shape_inline(
        &mut self,
        spans: &[InlineSpan],
        size: f32,
        max_width: Option<f32>,
    ) -> InlineShaped {
        let s = self.scale;
        let base_family = self.text.active_family().family();
        let attrs: Vec<(&str, Attrs)> = spans
            .iter()
            .enumerate()
            .map(|(i, sp)| (sp.text.as_str(), attrs_for(&sp.style, i, base_family)))
            .collect();
        let shaped = self
            .text
            .shape_rich(&attrs, size * s, max_width.map(|w| w * s));

        let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
        let mut decorations = Vec::new();
        let mut span_rects = Vec::with_capacity(shaped.glyphs.len());
        let line_thick = (size * s * 0.07).max(1.0);

        // Inline-Code-Hintergründe werden **nicht** pro Glyph gezeichnet (das ergäbe
        // ein scharfkantiges, volle-Zeilenhöhe-Band, das am Text klebt), sondern als
        // zusammenhängender Lauf gleicher Farbe pro Zeile zu **einem** gepolsterten,
        // gerundeten, vertikal zentrierten „Pill" zusammengefasst.
        const INLINE_CODE_PAD_X: f32 = 4.0; // logisches Polster links/rechts
        const INLINE_CODE_RADIUS: f32 = 5.0; // logischer Eckenradius
        const INLINE_CODE_H_FRAC: f32 = 0.82; // Pill-Höhe als Anteil der Zeilenhöhe
        struct BgRun {
            color: Color,
            line_top: f32,
            line_h: f32,
            x_min: f32,
            x_max: f32,
        }
        let flush_bg = |run: &BgRun, decs: &mut Vec<Decoration>| {
            let pad_x = INLINE_CODE_PAD_X * s;
            let pill_h = (run.line_h * INLINE_CODE_H_FRAC).max(1.0);
            let inset = (run.line_h - pill_h) * 0.5;
            decs.push(Decoration {
                kind: DecoKind::Background,
                x: run.x_min - pad_x,
                y: run.line_top + inset,
                w: (run.x_max - run.x_min) + pad_x * 2.0,
                h: pill_h,
                color: Some(run.color),
                radius: (INLINE_CODE_RADIUS * s).min(pill_h * 0.5),
            });
        };
        let mut bg_run: Option<BgRun> = None;

        for g in &shaped.glyphs {
            let style = spans.get(g.metadata).map(|sp| sp.style).unwrap_or_default();
            glyphs.push(PlacedGlyph {
                key: GlyphKey(g.cache_key),
                x: g.base_x as f32,
                y: g.base_y as f32,
                color: style.color,
            });
            // Zusammenhängende Inline-Code-Läufe (gleiche Farbe, gleiche Zeile) mergen.
            if let Some(bg) = style.background {
                let extend = matches!(
                    &bg_run,
                    Some(run) if run.color == bg && (run.line_top - g.line_top).abs() < 0.5
                );
                if extend {
                    let run = bg_run.as_mut().unwrap();
                    run.x_min = run.x_min.min(g.gx);
                    run.x_max = run.x_max.max(g.gx + g.gw);
                } else {
                    if let Some(run) = bg_run.take() {
                        flush_bg(&run, &mut decorations);
                    }
                    bg_run = Some(BgRun {
                        color: bg,
                        line_top: g.line_top,
                        line_h: g.line_height,
                        x_min: g.gx,
                        x_max: g.gx + g.gw,
                    });
                }
            } else if let Some(run) = bg_run.take() {
                flush_bg(&run, &mut decorations);
            }
            if style.underline {
                decorations.push(Decoration {
                    kind: DecoKind::Line,
                    x: g.gx,
                    y: g.baseline + size * s * 0.12,
                    w: g.gw,
                    h: line_thick,
                    color: style.color,
                    radius: 0.0,
                });
            }
            if style.strike {
                decorations.push(Decoration {
                    kind: DecoKind::Line,
                    x: g.gx,
                    y: g.baseline - size * s * 0.28,
                    w: g.gw,
                    h: line_thick,
                    color: style.color,
                    radius: 0.0,
                });
            }
            span_rects.push(SpanRect {
                index: g.metadata,
                rect: Rect::new(g.gx / s, g.line_top / s, g.gw / s, g.line_height / s),
            });
        }
        if let Some(run) = bg_run.take() {
            flush_bg(&run, &mut decorations);
        }

        let line_h = size * LINE_HEIGHT_FACTOR;
        InlineShaped {
            width: shaped.width / s,
            height: (shaped.height / s).max(line_h),
            glyphs,
            decorations,
            span_rects,
        }
    }

    fn draw_shaped(&mut self, shaped: &InlineShaped, origin: (f32, f32), default_color: Color) {
        let s = self.scale;
        let ox = (origin.0 * s).round();
        let oy = (origin.1 * s).round();

        // 1. Hintergründe (hinter dem Text). Inline-Code-Pills (radius > 0) werden
        // gerundet gezeichnet; `fill_round_rect` rechnet selbst in physische px und
        // tönt/blendet (Opacity) wie der Rest.
        for d in shaped.decorations.iter().filter(|d| d.kind == DecoKind::Background) {
            let color = d.color.unwrap_or(default_color);
            if d.radius >= 1.0 {
                let lr = Rect::new((ox + d.x) / s, (oy + d.y) / s, d.w / s, d.h / s);
                self.fill_round_rect(lr, d.radius / s, color);
            } else {
                let c = self.tinted(color);
                self.canvas.set_draw_color(to_sdl_color(c));
                let _ = self
                    .canvas
                    .fill_rect(FRect::new(ox + d.x, oy + d.y, d.w, d.h));
            }
        }

        // 2. Glyphen.
        for g in &shaped.glyphs {
            let entry = self.text.ensure_glyph(g.key.0);
            if entry.is_empty() {
                continue;
            }
            let color = g.color.unwrap_or(default_color);
            let a = self.alpha(color.a);
            let src = FRect::new(entry.x as f32, entry.y as f32, entry.w as f32, entry.h as f32);
            let dst = FRect::new(
                ox + g.x + entry.left as f32,
                oy + g.y - entry.top as f32,
                entry.w as f32,
                entry.h as f32,
            );
            {
                let tex = self.text.atlas_texture_mut();
                if entry.is_color {
                    tex.set_color_mod(255, 255, 255);
                } else {
                    tex.set_color_mod(color.r, color.g, color.b);
                }
                tex.set_alpha_mod(a);
            }
            let _ = self.canvas.copy(self.text.atlas_texture(), src, dst);
        }

        // 3. Linien (Unter-/Durchstrich) über dem Text.
        for d in shaped.decorations.iter().filter(|d| d.kind == DecoKind::Line) {
            let c = self.tinted(d.color.unwrap_or(default_color));
            self.canvas.set_draw_color(to_sdl_color(c));
            let _ = self
                .canvas
                .fill_rect(FRect::new(ox + d.x, oy + d.y, d.w, d.h));
        }
    }

    fn line_height(&self, size: f32) -> f32 {
        size * LINE_HEIGHT_FACTOR
    }

    fn draw_icon(&mut self, icon: Icon, rect: Rect, color: Color) {
        let s = self.scale;
        // Icon etwas kleiner als die Zelle; physische Zielgröße.
        let target = (rect.w.min(rect.h) * s * 0.86).max(1.0);
        let shaped = self.text.shape_icon(icon.codepoint(), target);

        // Glyphen rastern und ihre gemeinsame Ink-Bounding-Box (physisch) ermitteln.
        let mut placed: Vec<(crate::text::GlyphEntry, f32, f32)> = Vec::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for glyph in &shaped.glyphs {
            let entry = self.text.ensure_glyph(glyph.cache_key);
            if entry.is_empty() {
                continue;
            }
            let x0 = glyph.base_x as f32 + entry.left as f32;
            let y0 = glyph.base_y as f32 - entry.top as f32;
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x0 + entry.w as f32);
            max_y = max_y.max(y0 + entry.h as f32);
            placed.push((entry, x0, y0));
        }
        if placed.is_empty() {
            return;
        }

        // Ink-Box mittig in `rect` (physisch) ausrichten.
        let cx = (rect.x + rect.w * 0.5) * s;
        let cy = (rect.y + rect.h * 0.5) * s;
        let off_x = cx - (min_x + (max_x - min_x) * 0.5);
        let off_y = cy - (min_y + (max_y - min_y) * 0.5);

        let a = self.alpha(color.a);
        for (entry, x0, y0) in placed {
            let src = FRect::new(entry.x as f32, entry.y as f32, entry.w as f32, entry.h as f32);
            let dst = FRect::new(x0 + off_x, y0 + off_y, entry.w as f32, entry.h as f32);
            {
                let tex = self.text.atlas_texture_mut();
                tex.set_color_mod(color.r, color.g, color.b);
                tex.set_alpha_mod(a);
            }
            let _ = self.canvas.copy(self.text.atlas_texture(), src, dst);
        }
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    fn set_cursor(&mut self, cursor: Cursor) {
        if cursor == self.current_cursor {
            return;
        }
        let slot = match cursor {
            Cursor::Arrow => &self.cursor_arrow,
            Cursor::ResizeH => &self.cursor_resize_h,
            Cursor::Pointer => &self.cursor_hand,
        };
        if let Some(c) = slot {
            c.set();
            self.current_cursor = cursor;
        }
    }

    fn system_prefers_dark(&self) -> Option<bool> {
        // SAFETY: reiner Lese-FFI-Aufruf; SDL-Video ist initialisiert.
        match unsafe { sdl3::sys::video::SDL_GetSystemTheme() } {
            sdl3::sys::video::SDL_SYSTEM_THEME_DARK => Some(true),
            sdl3::sys::video::SDL_SYSTEM_THEME_LIGHT => Some(false),
            _ => None,
        }
    }

    fn set_clipboard(&mut self, text: &str) {
        let _ = self
            .canvas
            .window()
            .subsystem()
            .clipboard()
            .set_clipboard_text(text);
    }

    fn draw_video_frame(
        &mut self,
        key: u64,
        generation: u64,
        rect: Rect,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let needed = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || rgba.len() < needed {
            return;
        }
        // RGBA-Bytes (R,G,B,A) entsprechen auf Little-Endian dem SDL-Format
        // ABGR8888 (vgl. die Eckenmaske `build_corner_mask`).
        let format: PixelFormat = PixelFormatEnum::ABGR8888.into();

        let recreate = match self.video_textures.get(&key) {
            Some(vt) => vt.w != width || vt.h != height,
            None => true,
        };
        if recreate {
            let Ok(mut tex) = self.creator.create_texture_streaming(format, width, height) else {
                return;
            };
            tex.set_blend_mode(BlendMode::None);
            tex.set_scale_mode(ScaleMode::Linear);
            let _ = tex.update(None, &rgba[..needed], (width * 4) as usize);
            self.video_textures.insert(
                key,
                VideoTex {
                    tex,
                    generation,
                    w: width,
                    h: height,
                },
            );
        } else if let Some(vt) = self.video_textures.get_mut(&key) {
            if vt.generation != generation {
                let _ = vt.tex.update(None, &rgba[..needed], (width * 4) as usize);
                vt.generation = generation;
            }
        }

        // Letterbox: Seitenverhältnis erhalten, zentriert in `rect`.
        let aspect_src = width as f32 / height as f32;
        let aspect_dst = rect.w / rect.h;
        let (dw, dh) = if aspect_src > aspect_dst {
            (rect.w, rect.w / aspect_src)
        } else {
            (rect.h * aspect_src, rect.h)
        };
        let dx = rect.x + (rect.w - dw) * 0.5;
        let dy = rect.y + (rect.h - dh) * 0.5;
        let s = self.scale;
        let dst = FRect::new(dx * s, dy * s, dw * s, dh * s);

        if let Some(vt) = self.video_textures.get(&key) {
            let _ = self.canvas.copy(&vt.tex, None, dst);
        }
    }

    fn play_ringtone(&mut self, on: bool) {
        if let Some(ring) = &self.ring {
            ring.set(on);
        }
    }

    fn present(&mut self) {
        self.canvas.present();
    }
}

/// Öffnet ein Fenster und treibt den Render-/Event-Loop bis zum Beenden
/// (Fenster schließen oder Escape).
///
/// # Errors
/// Gibt eine Fehlermeldung zurück, wenn SDL3/Fenster/Renderer nicht
/// initialisiert werden können.
pub fn run(title: &str, width: u32, height: u32, app: &mut dyn App) -> Result<(), String> {
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let video = sdl.video().map_err(|e| e.to_string())?;

    let window = video
        .window(title, width, height)
        .position_centered()
        .resizable()
        .high_pixel_density()
        .build()
        .map_err(|e| e.to_string())?;

    let mut canvas = window.into_canvas();
    // Alpha-Blending für Primitive (`fill_rect`): ohne das ignoriert SDL den
    // Alpha-Kanal und halbtransparente Flächen (Dialog-Backdrop rgba(…,150),
    // Auswahl, Hover) würden deckend gezeichnet.
    canvas.set_blend_mode(BlendMode::Blend);
    // `texture_creator` lebt für die gesamte Loop und wird vom Renderer geliehen.
    let texture_creator = canvas.texture_creator();
    // Audio ist optional: ohne Gerät bleibt der Klingelton ein no-op.
    let audio = sdl.audio().ok();
    let mut renderer = Sdl3Renderer::new(canvas, &texture_creator, audio)?;
    let mut event_pump = sdl.event_pump().map_err(|e| e.to_string())?;

    // Text-Input inkl. IME global aktivieren (Fokus steuert das UI-Toolkit).
    video.text_input().start(renderer.canvas.window());

    // Höflicher FPS-Cap (~250 FPS), damit die App im Leerlauf keinen Kern
    // auslastet. Die gemessene CPU-Arbeitszeit pro Frame (`cpu_ms`) liegt weit
    // darunter und ist der eigentliche Performance-Beweis.
    let frame_target = Duration::from_micros(4_000);
    let mut last = Instant::now();
    let mut cpu_ms = 0.0f32;

    // Persistenter Maus-Zustand über Frames hinweg.
    let mut mouse = (0.0f32, 0.0f32);
    let mut mouse_down = false;

    'running: loop {
        let frame_start = Instant::now();

        let mut scroll_y = 0.0f32;
        let mut mouse_pressed = false;
        let mut mouse_released = false;
        let mut text = String::new();
        let mut keys: Vec<KeyPress> = Vec::new();
        let mut paste: Option<String> = None;
        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. } => break 'running,
                Event::MouseWheel { y, .. } => scroll_y += y,
                Event::MouseMotion { x, y, .. } => mouse = (x, y),
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    mouse = (x, y);
                    mouse_down = true;
                    mouse_pressed = true;
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    mouse = (x, y);
                    mouse_down = false;
                    mouse_released = true;
                }
                Event::TextInput { text: typed, .. } => text.push_str(&typed),
                Event::KeyDown {
                    keycode: Some(kc),
                    keymod,
                    ..
                } => {
                    let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
                    if ctrl && kc == Keycode::V {
                        paste = read_clipboard_markup(&video);
                    } else if ctrl && kc == Keycode::A {
                        keys.push(KeyPress {
                            key: Key::SelectAll,
                            shift,
                            ctrl,
                        });
                    } else if let Some(key) = map_keycode(kc) {
                        keys.push(KeyPress { key, shift, ctrl });
                    }
                }
                _ => {}
            }
        }

        renderer.update_scale();
        // Opacity ist ein per-Frame-Zustand: sicherheitshalber zurücksetzen, falls
        // ein Frame ihn nicht sauber zurückgestellt hat.
        renderer.opacity = 1.0;

        let dt = frame_start.duration_since(last).as_secs_f32();
        last = frame_start;

        let input = FrameInput {
            dt,
            scroll_y,
            viewport: renderer.logical_size(),
            cpu_ms,
            mouse,
            mouse_down,
            mouse_pressed,
            mouse_released,
            text,
            keys,
            paste,
        };

        let keep_running = app.frame(&input, &mut renderer);
        renderer.present();

        let work = frame_start.elapsed();
        cpu_ms = work.as_secs_f32() * 1000.0;
        if work < frame_target {
            std::thread::sleep(frame_target - work);
        }

        if !keep_running {
            break;
        }
    }

    Ok(())
}
