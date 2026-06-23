//! # modo-client-ui
//!
//! Die Darstellungsschicht des Desktop-Clients: ein SDL3-Backend plus ein
//! (ab M2 wachsendes) Immediate-Mode-Toolkit. Die Schicht ist bewusst
//! zustandsarm — der eigentliche Zustand lebt in `modo-client-core`.
//!
//! In M1 kommt der Text-Stack hinzu: [`text`] (cosmic-text-Shaping + Glyph-Atlas)
//! und die Text-Methoden des [`Renderer`]-Traits.

pub mod app;
pub mod backend;
pub mod geometry;
pub mod render;
pub mod text;
pub mod ui;

pub use app::{App, FrameInput, Key, KeyPress};
pub use backend::{run, Sdl3Renderer};
pub use geometry::{Color, Rect};
pub use render::Renderer;
pub use ui::{Id, TextField, Theme, Ui, UiState};
