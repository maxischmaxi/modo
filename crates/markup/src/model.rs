//! Das Dokumentmodell von modo-Markup — die strukturierte Repräsentation einer
//! Rich-Text-Nachricht („unser Format").
//!
//! Eine Nachricht ist eine Folge von [`Block`]s (Absätze, Listen, Code-Blöcke,
//! Zitate …). Block-Inhalte bestehen aus [`Inline`]-Spannen (Text, fett, kursiv,
//! Links …). Dieses Modell ist UI-unabhängig und rein logisch — die Darstellung
//! (Layout/Zeichnen) lebt in der UI-Schicht, die Wire-/DB-Form ist die
//! serialisierte Markup-Zeichenkette (siehe [`crate::serialize`]).

/// Eine vollständige Rich-Text-Nachricht als Folge von Blöcken.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
}

impl Document {
    #[must_use]
    pub fn new(blocks: Vec<Block>) -> Self {
        Self { blocks }
    }

    /// `true`, wenn das Dokument keinerlei sichtbaren Inhalt trägt.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Reiner Text ohne jede Formatierung — für Vorschauen, Suche, Benachrichtigungen.
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            b.write_plain(&mut out);
        }
        out
    }
}

/// Ein Block-Element (nimmt eine ganze Zeilenbreite ein).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Ein Absatz aus Inline-Inhalt (mit ggf. weichen Zeilenumbrüchen).
    Paragraph(Vec<Inline>),
    /// Überschrift der Ebene 1–3.
    Heading { level: u8, content: Vec<Inline> },
    /// Vorformatierter Code-Block (Mehrzeiler), optional mit Sprach-Tag.
    CodeBlock { lang: Option<String>, code: String },
    /// Zitatblock — enthält selbst wieder Blöcke (verschachtelbar).
    Quote(Vec<Block>),
    /// Aufzählung oder nummerierte Liste.
    List(ListBlock),
    /// Horizontale Trennlinie.
    Divider,
}

impl Block {
    fn write_plain(&self, out: &mut String) {
        match self {
            Block::Paragraph(inl) | Block::Heading { content: inl, .. } => {
                write_inlines_plain(inl, out);
            }
            Block::CodeBlock { code, .. } => out.push_str(code),
            Block::Quote(blocks) => {
                for (i, b) in blocks.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    b.write_plain(out);
                }
            }
            Block::List(list) => {
                for (i, item) in list.items.iter().enumerate() {
                    if i > 0 {
                        out.push('\n');
                    }
                    for (j, b) in item.blocks.iter().enumerate() {
                        if j > 0 {
                            out.push('\n');
                        }
                        b.write_plain(out);
                    }
                }
            }
            Block::Divider => {}
        }
    }
}

/// Aufzählung (`ordered = false`) oder nummerierte Liste (`ordered = true`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListBlock {
    pub ordered: bool,
    /// Startnummer nummerierter Listen (z. B. `3.` → `start = 3`).
    pub start: u64,
    pub items: Vec<ListItem>,
}

/// Ein Listeneintrag — kann selbst Blöcke (inkl. verschachtelter Listen) tragen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub blocks: Vec<Block>,
}

/// Ein Inline-Element innerhalb eines Blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    /// Reiner Text.
    Text(String),
    /// **Fett**.
    Strong(Vec<Inline>),
    /// *Kursiv*.
    Emphasis(Vec<Inline>),
    /// ~~Durchgestrichen~~.
    Strike(Vec<Inline>),
    /// `Inline-Code` (kein verschachteltes Markup).
    Code(String),
    /// Link mit Ziel und Inline-Beschriftung.
    Link { href: String, content: Vec<Inline> },
    /// Weicher Zeilenumbruch innerhalb eines Absatzes.
    SoftBreak,
}

fn write_inlines_plain(inlines: &[Inline], out: &mut String) {
    for inl in inlines {
        match inl {
            Inline::Text(t) | Inline::Code(t) => out.push_str(t),
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strike(c) => {
                write_inlines_plain(c, out);
            }
            Inline::Link { content, href } => {
                if content.is_empty() {
                    out.push_str(href);
                } else {
                    write_inlines_plain(content, out);
                }
            }
            Inline::SoftBreak => out.push('\n'),
        }
    }
}
