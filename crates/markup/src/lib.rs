//! # modo-markup
//!
//! Das Rich-Text-Format der modo-Chatbox. Eine Nachricht wird auf der Leitung
//! und in der DB als **Markup-Text** (ein toleranter CommonMark-Subset)
//! gespeichert — das hält Server, Protokoll und Persistenz unverändert und
//! bleibt rückwärtskompatibel zu reinem Klartext. Diese Crate stellt bereit:
//!
//! * das strukturierte [`Document`]-Modell (Blöcke + Inline-Spannen),
//! * [`parse`] — Markup-Text → [`Document`] (für das Rendern),
//! * [`serialize`] — [`Document`] → Markup-Text (kanonische Ausgabe),
//! * [`html_to_document`] / [`html_to_markup`] — den Konverter für eingefügten
//!   Rich-Text (Browser, Google Docs, Word, Slack …).
//!
//! Die Crate ist UI- und plattformunabhängig und enthält keine externen
//! Abhängigkeiten; die eigentliche Darstellung lebt in der Client-UI.

mod html;
mod model;
mod parse;
mod serialize;

pub use html::{html_to_document, html_to_markup};
pub use model::{Block, Document, Inline, ListBlock, ListItem};
pub use parse::{parse, parse_inlines};
pub use serialize::serialize;

#[cfg(test)]
mod tests;
