//! # modo-client-ui
//!
//! Die Darstellungsschicht des Desktop-Clients: ein SDL3-Backend plus ein
//! (ab M2 wachsendes) Immediate-Mode-Toolkit. Die Schicht ist bewusst
//! zustandsarm — der eigentliche Zustand lebt in `modo-client-core`.
//!
//! In M1 kommt der Text-Stack hinzu: [`text`] (cosmic-text-Shaping + Glyph-Atlas)
//! und die Text-Methoden des [`Renderer`]-Traits.

pub mod app;
mod audio;
pub mod backend;
pub mod geometry;
pub mod highlight;
pub mod icons;
pub mod render;
pub mod richtext;
pub mod text;
pub mod theme;
pub mod ui;

pub use app::{App, FrameInput, Key, KeyPress};
pub use backend::{run, Sdl3Renderer};
pub use geometry::{Color, Fill, Rect};
pub use highlight::Highlighter;
pub use icons::Icon;
pub use render::{Cursor, InlineShaped, InlineSpan, Renderer, TextStyle};
pub use theme::{
    build_tokens, Appearance, EffectiveMode, FontChoice, Mode, Scheme, Tokens, Typography,
};
pub use richtext::{build_message, measure_message, CodeRegion, MessageLayout, MsgTheme};
pub use ui::{
    composer_content_height, draw_tooltips, Composer, ComposerAction, Dialog, DialogResponse,
    DragState, Id, ItemStatus, TextField, Theme, Ui, UiState,
};
