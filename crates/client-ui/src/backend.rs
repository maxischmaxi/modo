//! SDL3-Backend: konkreter [`Renderer`] (inkl. Text über den Glyph-Atlas) und
//! der Fenster-/Event-Loop.

use std::time::{Duration, Instant};

use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::MouseButton;
use sdl3::pixels::Color as SdlColor;
use sdl3::rect::Rect as SdlRect;
use sdl3::render::{Canvas, ClippingRect, FRect, TextureCreator};
use sdl3::video::{Window, WindowContext};

use crate::app::{App, FrameInput, Key, KeyPress};
use crate::geometry::{Color, Rect};
use crate::render::Renderer;
use crate::text::{TextRenderer, LINE_HEIGHT_FACTOR};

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
}

fn to_sdl_color(c: Color) -> SdlColor {
    SdlColor::RGBA(c.r, c.g, c.b, c.a)
}

/// Bildet SDL-Keycodes auf die Editier-/Navigationstasten des Toolkits ab.
fn map_keycode(kc: Keycode) -> Option<Key> {
    Some(match kc {
        Keycode::Return => Key::Enter,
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

impl<'tc> Sdl3Renderer<'tc> {
    fn new(
        canvas: Canvas<Window>,
        creator: &'tc TextureCreator<WindowContext>,
    ) -> Result<Self, String> {
        let text = TextRenderer::new(creator)?;
        let mut me = Self {
            canvas,
            text,
            scale: 1.0,
        };
        me.update_scale();
        Ok(me)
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

    fn clear(&mut self, color: Color) {
        self.canvas.set_draw_color(to_sdl_color(color));
        self.canvas.clear();
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        let s = self.scale;
        self.canvas.set_draw_color(to_sdl_color(color));
        let _ = self
            .canvas
            .fill_rect(FRect::new(rect.x * s, rect.y * s, rect.w * s, rect.h * s));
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

            {
                let tex = self.text.atlas_texture_mut();
                if entry.is_color {
                    tex.set_color_mod(255, 255, 255);
                } else {
                    tex.set_color_mod(color.r, color.g, color.b);
                }
                tex.set_alpha_mod(color.a);
            }
            let _ = self.canvas.copy(self.text.atlas_texture(), src, dst);
        }
    }

    fn measure_text(&mut self, text: &str, size: f32, max_width: Option<f32>) -> (f32, f32) {
        let s = self.scale;
        let shaped = self.text.shape(text, size * s, max_width.map(|w| w * s));
        (shaped.width / s, shaped.height / s)
    }

    fn line_height(&self, size: f32) -> f32 {
        size * LINE_HEIGHT_FACTOR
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

    let canvas = window.into_canvas();
    // `texture_creator` lebt für die gesamte Loop und wird vom Renderer geliehen.
    let texture_creator = canvas.texture_creator();
    let mut renderer = Sdl3Renderer::new(canvas, &texture_creator)?;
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
                        paste = video.clipboard().clipboard_text().ok();
                    } else if let Some(key) = map_keycode(kc) {
                        keys.push(KeyPress { key, shift, ctrl });
                    }
                }
                _ => {}
            }
        }

        renderer.update_scale();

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
