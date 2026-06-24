//! Serializer: [`Document`] → modo-Markup-Text.
//!
//! Inverses Gegenstück zu [`crate::parse`]. Hauptzweck ist die Ausgabe des
//! HTML→Document-Konverters: eingefügter Rich-Text wird zu kanonischem Markup,
//! das der Nutzer im Composer weiterbearbeiten kann.

use crate::model::{Block, Document, Inline, ListBlock};

/// Serialisiert ein [`Document`] zu modo-Markup.
#[must_use]
pub fn serialize(doc: &Document) -> String {
    doc.blocks
        .iter()
        .map(block_to_string)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn block_to_string(block: &Block) -> String {
    match block {
        Block::Paragraph(inl) => inlines_to_string(inl),
        Block::Heading { level, content } => {
            format!("{} {}", "#".repeat(*level as usize), inlines_to_string(content))
        }
        Block::CodeBlock { lang, code } => {
            format!("```{}\n{}\n```", lang.clone().unwrap_or_default(), code)
        }
        Block::Quote(blocks) => {
            let inner = blocks
                .iter()
                .map(block_to_string)
                .collect::<Vec<_>>()
                .join("\n\n");
            if inner.is_empty() {
                ">".to_string()
            } else {
                inner
                    .split('\n')
                    .map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        Block::List(list) => list_to_string(list),
        Block::Divider => "---".to_string(),
    }
}

fn list_to_string(list: &ListBlock) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut num = list.start;
    for item in &list.items {
        let marker = if list.ordered {
            let m = format!("{num}. ");
            num += 1;
            m
        } else {
            "- ".to_string()
        };
        let indent = " ".repeat(marker.len());
        let body = item
            .blocks
            .iter()
            .map(block_to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let mut first = true;
        for l in body.split('\n') {
            if first {
                lines.push(format!("{marker}{l}"));
                first = false;
            } else {
                lines.push(format!("{indent}{l}"));
            }
        }
        if first {
            lines.push(marker.trim_end().to_string());
        }
    }
    lines.join("\n")
}

fn inlines_to_string(inlines: &[Inline]) -> String {
    let mut s = String::new();
    for inl in inlines {
        inline_to_string(inl, &mut s);
    }
    s
}

fn inline_to_string(inl: &Inline, s: &mut String) {
    match inl {
        Inline::Text(t) => s.push_str(&escape_text(t)),
        Inline::Strong(c) => {
            s.push_str("**");
            s.push_str(&inlines_to_string(c));
            s.push_str("**");
        }
        Inline::Emphasis(c) => {
            s.push('*');
            s.push_str(&inlines_to_string(c));
            s.push('*');
        }
        Inline::Strike(c) => {
            s.push_str("~~");
            s.push_str(&inlines_to_string(c));
            s.push_str("~~");
        }
        Inline::Code(t) => s.push_str(&code_span(t)),
        Inline::Link { href, content } => {
            let is_bare = matches!(content.as_slice(), [Inline::Text(t)] if t == href);
            if content.is_empty() || is_bare {
                s.push('<');
                s.push_str(href);
                s.push('>');
            } else {
                s.push('[');
                s.push_str(&inlines_to_string(content));
                s.push_str("](");
                s.push_str(href);
                s.push(')');
            }
        }
        Inline::SoftBreak => s.push('\n'),
    }
}

fn escape_text(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '~' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn code_span(t: &str) -> String {
    let max_run = t
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(max_run + 1);
    let pad = if t.is_empty() || t.starts_with('`') || t.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{t}{pad}{fence}")
}
