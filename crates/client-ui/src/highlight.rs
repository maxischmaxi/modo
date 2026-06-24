//! Syntax-Highlighting für Code-Blöcke (syntect + two-face).
//!
//! `two-face` liefert eine umfangreiche `SyntaxSet` (syntect-Defaults **plus**
//! Extras wie TypeScript, TOML, Dockerfile …) — damit deckt ` ```sprache ` „alle
//! erdenklichen Sprachen" ab, wie man es aus Markdown kennt. Ohne (oder mit
//! unbekannter) Sprache wird **nicht** gehighlightet — der Block bleibt schlicht
//! („text"). Regex-Engine ist `fancy-regex` (rein Rust, kein C-Oniguruma).

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use two_face::re_exports::syntect::easy::HighlightLines;
use two_face::re_exports::syntect::highlighting::{Color as SynColor, Theme};
use two_face::re_exports::syntect::parsing::SyntaxSet;
use two_face::re_exports::syntect::util::LinesWithEndings;

use crate::geometry::Color;

/// Eine gehighlightete Zeile: Folge gefärbter Textstücke (ohne Zeilenumbruch).
pub type HiLine = Vec<(String, Color)>;

/// Lädt Syntaxe + Themes einmalig und highlightet Code-Blöcke (mit Cache).
///
/// Hält je ein dunkles und ein helles Theme vor; [`Self::set_dark`] schaltet
/// passend zum Farbmodus um (und leert den themeabhängigen Cache).
pub struct Highlighter {
    syntaxes: SyntaxSet,
    dark: Theme,
    light: Theme,
    default_fg_dark: Color,
    default_fg_light: Color,
    /// Aktuell dunkles Theme aktiv?
    is_dark: bool,
    /// Cache: Hash(lang, code) → gehighlightete Zeilen (für das aktive Theme).
    cache: RefCell<HashMap<u64, Rc<Vec<HiLine>>>>,
}

impl Highlighter {
    #[must_use]
    pub fn new() -> Self {
        let themes = two_face::theme::extra();
        let dark = themes
            .get(two_face::theme::EmbeddedThemeName::Base16OceanDark)
            .clone();
        let light = themes
            .get(two_face::theme::EmbeddedThemeName::Base16OceanLight)
            .clone();
        let default_fg_dark = dark
            .settings
            .foreground
            .map_or(Color::rgb(220, 223, 228), conv);
        let default_fg_light = light
            .settings
            .foreground
            .map_or(Color::rgb(40, 44, 52), conv);
        Self {
            syntaxes: two_face::syntax::extra_newlines(),
            dark,
            light,
            default_fg_dark,
            default_fg_light,
            is_dark: true,
            cache: RefCell::new(HashMap::new()),
        }
    }

    /// Schaltet zwischen hellem und dunklem Syntax-Theme um. Leert den Cache, da
    /// die gecachten Farben themeabhängig sind.
    pub fn set_dark(&mut self, dark: bool) {
        if self.is_dark != dark {
            self.is_dark = dark;
            self.cache.borrow_mut().clear();
        }
    }

    fn theme(&self) -> &Theme {
        if self.is_dark {
            &self.dark
        } else {
            &self.light
        }
    }

    /// Die Standard-Textfarbe des aktiven Themes.
    #[must_use]
    pub fn default_fg(&self) -> Color {
        if self.is_dark {
            self.default_fg_dark
        } else {
            self.default_fg_light
        }
    }

    /// Highlightet `code` für `lang`. Gibt `None` zurück, wenn keine oder eine
    /// unbekannte Sprache angegeben ist (→ Aufrufer rendert schlicht).
    pub fn highlight(&self, code: &str, lang: Option<&str>) -> Option<Rc<Vec<HiLine>>> {
        let lang = lang?.trim();
        if lang.is_empty() {
            return None;
        }
        let syntax = self.syntaxes.find_syntax_by_token(lang)?;

        let mut hasher = DefaultHasher::new();
        lang.hash(&mut hasher);
        code.hash(&mut hasher);
        let key = hasher.finish();
        if let Some(cached) = self.cache.borrow().get(&key) {
            return Some(cached.clone());
        }

        let mut hl = HighlightLines::new(syntax, self.theme());
        let mut lines: Vec<HiLine> = Vec::new();
        for line in LinesWithEndings::from(code) {
            match hl.highlight_line(line, &self.syntaxes) {
                Ok(ranges) => {
                    let spans = ranges
                        .into_iter()
                        .filter_map(|(style, txt)| {
                            let t = txt.trim_end_matches(['\n', '\r']);
                            (!t.is_empty()).then(|| (t.to_string(), conv(style.foreground)))
                        })
                        .collect();
                    lines.push(spans);
                }
                Err(_) => {
                    let t = line.trim_end_matches(['\n', '\r']);
                    lines.push(vec![(t.to_string(), self.default_fg())]);
                }
            }
        }

        let rc = Rc::new(lines);
        self.cache.borrow_mut().insert(key, rc.clone());
        Some(rc)
    }
}

impl Default for Highlighter {
    fn default() -> Self {
        Self::new()
    }
}

fn conv(c: SynColor) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typescript_highlights_with_multiple_colors() {
        let h = Highlighter::new();
        let code = "const x: number = 42;\nfunction f() { return x; }";
        let lines = h
            .highlight(code, Some("typescript"))
            .expect("TypeScript muss erkannt werden");
        assert_eq!(lines.len(), 2);
        // Mehr als eine Farbe über den ganzen Block → es wird wirklich gehighlightet.
        let mut colors = std::collections::HashSet::new();
        for line in lines.iter() {
            for (_, c) in line {
                colors.insert((c.r, c.g, c.b));
            }
        }
        assert!(colors.len() > 1, "Highlighting sollte mehrere Farben erzeugen");
    }

    #[test]
    fn ts_extension_token_also_works() {
        let h = Highlighter::new();
        assert!(h.highlight("let a = 1;", Some("ts")).is_some());
    }

    #[test]
    fn no_or_unknown_language_is_plain() {
        let h = Highlighter::new();
        assert!(h.highlight("egal was", None).is_none());
        assert!(h.highlight("egal was", Some("")).is_none());
        assert!(h
            .highlight("egal was", Some("definitiv-keine-sprache"))
            .is_none());
        assert!(h.highlight("plain", Some("text")).is_none());
    }
}
