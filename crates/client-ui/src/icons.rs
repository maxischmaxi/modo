//! Lucide-Icons als eingebettete Icon-Font.
//!
//! Statt eines SVG-Rasterizers nutzen wir die offizielle **Lucide-Icon-Font**
//! (`assets/lucide.ttf`): sie wird in das cosmic-text-`FontSystem` geladen und
//! über den bestehenden Glyph-Atlas gerendert — dieselbe Pipeline wie für Text,
//! also scharf bei jedem DPI und tintbar (die Icons sind einfarbige Glyphen).
//!
//! Die Codepoints stammen aus `lucide-static/font/info.json` (Private-Use-Area).

/// Die eingebettete Lucide-TTF (in das `FontSystem` geladen, Familie „lucide").
pub const LUCIDE_TTF: &[u8] = include_bytes!("../assets/lucide.ttf");

/// Ein verwendetes Lucide-Icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Bold,
    Italic,
    Strikethrough,
    /// Inline-Code (`code`, `</>`).
    Code,
    /// Codeblock (`square-code`).
    CodeBlock,
    Link,
    /// Aufzählung (`list`).
    List,
    /// Nummerierte Liste (`list-ordered`).
    ListOrdered,
    /// Zitat (`text-quote`).
    Quote,
    Plus,
    X,
    Check,
    Users,
    /// Kopieren (zwei überlappende Blätter).
    Copy,
    /// Aufgeklappte Gruppe (`chevron-down`).
    ChevronDown,
    /// Zugeklappte Gruppe (`chevron-right`).
    ChevronRight,
    /// Einstellungen (Zahnrad, `settings`).
    Settings,
    /// Telefon/Anruf (`phone`).
    Phone,
    /// Auflegen (`phone-off`).
    PhoneOff,
    /// Kamera/Video (`video`).
    Video,
    /// Video aus (`video-off`).
    VideoOff,
    /// Mikrofon (`mic`).
    Mic,
    /// Mikrofon aus (`mic-off`).
    MicOff,
}

impl Icon {
    /// Das Private-Use-Area-Zeichen dieses Icons in der Lucide-Font.
    #[must_use]
    pub fn codepoint(self) -> char {
        let cp: u32 = match self {
            Icon::Bold => 0xE05D,
            Icon::Italic => 0xE0FB,
            Icon::Strikethrough => 0xE177,
            Icon::Code => 0xE093,
            Icon::CodeBlock => 0xE16B,
            Icon::Link => 0xE102,
            Icon::List => 0xE106,
            Icon::ListOrdered => 0xE1D1,
            Icon::Quote => 0xE49E,
            Icon::Plus => 0xE13D,
            Icon::X => 0xE1B2,
            Icon::Check => 0xE06C,
            Icon::Users => 0xE1A4,
            Icon::Copy => 0xE09E,
            Icon::ChevronDown => 0xE06D,
            Icon::ChevronRight => 0xE06F,
            Icon::Settings => 0xE154,
            Icon::Phone => 0xE133,
            Icon::PhoneOff => 0xE138,
            Icon::Video => 0xE1A5,
            Icon::VideoOff => 0xE1A6,
            Icon::Mic => 0xE118,
            Icon::MicOff => 0xE119,
        };
        char::from_u32(cp).unwrap_or('\u{fffd}')
    }

    /// Alle verwendeten Icons (für Tests/Vollständigkeit).
    #[must_use]
    pub fn all() -> [Icon; 23] {
        [
            Icon::Bold,
            Icon::Italic,
            Icon::Strikethrough,
            Icon::Code,
            Icon::CodeBlock,
            Icon::Link,
            Icon::List,
            Icon::ListOrdered,
            Icon::Quote,
            Icon::Plus,
            Icon::X,
            Icon::Check,
            Icon::Users,
            Icon::Copy,
            Icon::ChevronDown,
            Icon::ChevronRight,
            Icon::Settings,
            Icon::Phone,
            Icon::PhoneOff,
            Icon::Video,
            Icon::VideoOff,
            Icon::Mic,
            Icon::MicOff,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};

    /// Verifiziert headless (ohne SDL), dass die eingebettete Lucide-Font lädt,
    /// ihr Familienname auflösbar ist und **jeder** verwendete Codepoint ein
    /// echtes Glyph **aus dieser Font** hat (nicht `.notdef`/Fallback).
    #[test]
    fn lucide_font_loads_and_every_icon_has_a_glyph() {
        let mut fs = FontSystem::new();
        let before = fs.db().len();
        fs.db_mut().load_font_data(LUCIDE_TTF.to_vec());
        assert!(fs.db().len() > before, "Font wurde nicht geladen");

        let face = fs.db().faces().nth(before).expect("neue Face");
        let face_id = face.id;
        let family = face
            .families
            .first()
            .map(|(n, _)| n.clone())
            .expect("Familienname");

        let mut buffer = Buffer::new(&mut fs, Metrics::new(24.0, 31.0));
        for icon in Icon::all() {
            let text = icon.codepoint().to_string();
            let attrs = Attrs::new().family(Family::Name(&family));
            buffer.set_text(&mut fs, &text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut fs, false);
            let mut ok = false;
            for run in buffer.layout_runs() {
                for g in run.glyphs.iter() {
                    if g.font_id == face_id && g.glyph_id != 0 {
                        ok = true;
                    }
                }
            }
            assert!(
                ok,
                "Icon {:?} (U+{:04X}) hat kein Glyph in der Lucide-Font",
                icon,
                icon.codepoint() as u32
            );
        }
    }
}
