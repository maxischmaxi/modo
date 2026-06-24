//! Tests für Parser, Serializer und HTML-Konverter.

use crate::model::{Block, Inline};
use crate::{html_to_document, html_to_markup, parse, parse_inlines, serialize};

fn text(s: &str) -> Inline {
    Inline::Text(s.to_string())
}

// --- Inline-Parser ---

#[test]
fn inline_plain() {
    assert_eq!(parse_inlines("hallo welt"), vec![text("hallo welt")]);
}

#[test]
fn inline_bold_italic_strike() {
    assert_eq!(
        parse_inlines("**fett**"),
        vec![Inline::Strong(vec![text("fett")])]
    );
    assert_eq!(
        parse_inlines("*kursiv*"),
        vec![Inline::Emphasis(vec![text("kursiv")])]
    );
    assert_eq!(
        parse_inlines("_kursiv_"),
        vec![Inline::Emphasis(vec![text("kursiv")])]
    );
    assert_eq!(
        parse_inlines("~~weg~~"),
        vec![Inline::Strike(vec![text("weg")])]
    );
}

#[test]
fn inline_nested_bold_in_italic() {
    assert_eq!(
        parse_inlines("*a **b** c*"),
        vec![Inline::Emphasis(vec![
            text("a "),
            Inline::Strong(vec![text("b")]),
            text(" c"),
        ])]
    );
}

#[test]
fn inline_code_keeps_literal_markup() {
    assert_eq!(
        parse_inlines("`a*b*c`"),
        vec![Inline::Code("a*b*c".to_string())]
    );
}

#[test]
fn inline_code_double_backtick() {
    assert_eq!(
        parse_inlines("`` a`b ``"),
        vec![Inline::Code("a`b".to_string())]
    );
}

#[test]
fn underscore_inside_word_is_literal() {
    assert_eq!(parse_inlines("snake_case_name"), vec![text("snake_case_name")]);
}

#[test]
fn inline_link_labeled() {
    assert_eq!(
        parse_inlines("[modo](https://example.com)"),
        vec![Inline::Link {
            href: "https://example.com".to_string(),
            content: vec![text("modo")],
        }]
    );
}

#[test]
fn inline_bare_autolink() {
    assert_eq!(
        parse_inlines("siehe https://example.com/x toll"),
        vec![
            text("siehe "),
            Inline::Link {
                href: "https://example.com/x".to_string(),
                content: vec![text("https://example.com/x")],
            },
            text(" toll"),
        ]
    );
}

#[test]
fn inline_bare_autolink_trailing_punct() {
    let inl = parse_inlines("besuch https://example.com.");
    assert_eq!(
        inl,
        vec![
            text("besuch "),
            Inline::Link {
                href: "https://example.com".to_string(),
                content: vec![text("https://example.com")],
            },
            text("."),
        ]
    );
}

#[test]
fn inline_escape() {
    assert_eq!(parse_inlines(r"\*nicht fett\*"), vec![text("*nicht fett*")]);
}

#[test]
fn unmatched_delimiter_is_literal() {
    assert_eq!(parse_inlines("2 * 3 = 6"), vec![text("2 * 3 = 6")]);
}

// --- Block-Parser ---

#[test]
fn paragraph_softbreaks() {
    let doc = parse("zeile eins\nzeile zwei");
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![
            text("zeile eins"),
            Inline::SoftBreak,
            text("zeile zwei"),
        ])]
    );
}

#[test]
fn two_paragraphs() {
    let doc = parse("a\n\nb");
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph(vec![text("a")]),
            Block::Paragraph(vec![text("b")]),
        ]
    );
}

#[test]
fn heading() {
    let doc = parse("## Titel");
    assert_eq!(
        doc.blocks,
        vec![Block::Heading {
            level: 2,
            content: vec![text("Titel")],
        }]
    );
}

#[test]
fn fenced_code_block_with_lang() {
    let doc = parse("```rust\nfn main() {}\n```");
    assert_eq!(
        doc.blocks,
        vec![Block::CodeBlock {
            lang: Some("rust".to_string()),
            code: "fn main() {}".to_string(),
        }]
    );
}

#[test]
fn code_block_preserves_markup_chars() {
    let doc = parse("```\n*not bold*\n# not heading\n```");
    assert_eq!(
        doc.blocks,
        vec![Block::CodeBlock {
            lang: None,
            code: "*not bold*\n# not heading".to_string(),
        }]
    );
}

#[test]
fn bullet_list() {
    let doc = parse("- eins\n- zwei");
    let Block::List(list) = &doc.blocks[0] else {
        panic!("erwartet Liste, war {:?}", doc.blocks);
    };
    assert!(!list.ordered);
    assert_eq!(list.items.len(), 2);
    assert_eq!(list.items[0].blocks, vec![Block::Paragraph(vec![text("eins")])]);
}

#[test]
fn ordered_list_start() {
    let doc = parse("3. drei\n4. vier");
    let Block::List(list) = &doc.blocks[0] else {
        panic!("erwartet Liste");
    };
    assert!(list.ordered);
    assert_eq!(list.start, 3);
    assert_eq!(list.items.len(), 2);
}

#[test]
fn nested_list() {
    let doc = parse("- oben\n  - innen\n- oben2");
    let Block::List(list) = &doc.blocks[0] else {
        panic!("erwartet Liste");
    };
    assert_eq!(list.items.len(), 2);
    // Erster Eintrag trägt Text + verschachtelte Liste.
    let has_nested = list.items[0]
        .blocks
        .iter()
        .any(|b| matches!(b, Block::List(_)));
    assert!(has_nested, "erste Ebene sollte verschachtelte Liste haben: {:?}", list.items[0].blocks);
}

#[test]
fn blockquote() {
    let doc = parse("> zitat\n> zweite zeile");
    let Block::Quote(blocks) = &doc.blocks[0] else {
        panic!("erwartet Quote");
    };
    assert_eq!(
        blocks,
        &vec![Block::Paragraph(vec![
            text("zitat"),
            Inline::SoftBreak,
            text("zweite zeile"),
        ])]
    );
}

#[test]
fn divider() {
    let doc = parse("oben\n\n---\n\nunten");
    assert!(doc.blocks.contains(&Block::Divider));
}

#[test]
fn plain_text_passthrough() {
    // Klartext ohne Markup bleibt ein einfacher Absatz (Rückwärtskompatibilität).
    let doc = parse("nur ganz normaler text");
    assert_eq!(doc.blocks, vec![Block::Paragraph(vec![text("nur ganz normaler text")])]);
}

// --- Serializer / Round-trip ---

#[test]
fn roundtrip_rich() {
    let src = "Ein **fetter** und *kursiver* Text mit `code` und [link](https://x.de).";
    let doc = parse(src);
    let out = serialize(&doc);
    // Re-Parsen muss dasselbe Dokument ergeben.
    assert_eq!(parse(&out).blocks, doc.blocks);
}

#[test]
fn roundtrip_list_and_code() {
    let src = "- a\n- b\n\n```\ncode hier\n```";
    let doc = parse(src);
    assert_eq!(parse(&serialize(&doc)).blocks, doc.blocks);
}

#[test]
fn serialize_escapes_markup_in_text() {
    // Ein roher Stern im Text muss beim Serialisieren escaped werden, damit er
    // beim Re-Parsen nicht zu Kursiv wird.
    let d = crate::Document::new(vec![Block::Paragraph(vec![text("2 * 3")])]);
    assert_eq!(serialize(&d), r"2 \* 3");
    assert_eq!(parse(&serialize(&d)).blocks, d.blocks);
}

// --- HTML-Konverter ---

#[test]
fn html_bold_italic() {
    let doc = html_to_document("<b>fett</b> und <i>kursiv</i>");
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![
            Inline::Strong(vec![text("fett")]),
            text(" und "),
            Inline::Emphasis(vec![text("kursiv")]),
        ])]
    );
}

#[test]
fn html_strong_em_aliases() {
    let doc = html_to_document("<strong>a</strong><em>b</em>");
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![
            Inline::Strong(vec![text("a")]),
            Inline::Emphasis(vec![text("b")]),
        ])]
    );
}

#[test]
fn html_link() {
    let doc = html_to_document(r#"<a href="https://example.com">hier</a>"#);
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![Inline::Link {
            href: "https://example.com".to_string(),
            content: vec![text("hier")],
        }])]
    );
}

#[test]
fn html_unordered_list() {
    let doc = html_to_document("<ul><li>eins</li><li>zwei</li></ul>");
    let Block::List(list) = &doc.blocks[0] else {
        panic!("erwartet Liste, war {:?}", doc.blocks);
    };
    assert!(!list.ordered);
    assert_eq!(list.items.len(), 2);
}

#[test]
fn html_ordered_list_start() {
    let doc = html_to_document(r#"<ol start="2"><li>x</li></ol>"#);
    let Block::List(list) = &doc.blocks[0] else {
        panic!("erwartet Liste");
    };
    assert!(list.ordered);
    assert_eq!(list.start, 2);
}

#[test]
fn html_code_block() {
    let doc = html_to_document("<pre>fn main() {\n    body\n}</pre>");
    assert_eq!(
        doc.blocks,
        vec![Block::CodeBlock {
            lang: None,
            code: "fn main() {\n    body\n}".to_string(),
        }]
    );
}

#[test]
fn html_inline_code() {
    let doc = html_to_document("nimm <code>x + 1</code> davon");
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![
            text("nimm "),
            Inline::Code("x + 1".to_string()),
            text(" davon"),
        ])]
    );
}

#[test]
fn html_blockquote() {
    let doc = html_to_document("<blockquote><p>zitiert</p></blockquote>");
    assert_eq!(
        doc.blocks,
        vec![Block::Quote(vec![Block::Paragraph(vec![text("zitiert")])])]
    );
}

#[test]
fn html_paragraphs_and_br() {
    let doc = html_to_document("<p>eins<br>zwei</p><p>drei</p>");
    assert_eq!(
        doc.blocks,
        vec![
            Block::Paragraph(vec![text("eins"), Inline::SoftBreak, text("zwei")]),
            Block::Paragraph(vec![text("drei")]),
        ]
    );
}

#[test]
fn html_google_docs_style_bold() {
    // Google Docs verpackt Fettung als <span style="font-weight:700">.
    let doc = html_to_document(
        r#"<p dir="ltr"><span style="font-weight:700;">wichtig</span> normal</p>"#,
    );
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![
            Inline::Strong(vec![text("wichtig")]),
            text(" normal"),
        ])]
    );
}

#[test]
fn html_b_with_normal_weight_is_not_bold() {
    // Google Docs umschließt alles mit <b style="font-weight:normal">.
    let doc = html_to_document(r#"<b style="font-weight:normal">text</b>"#);
    assert_eq!(doc.blocks, vec![Block::Paragraph(vec![text("text")])]);
}

#[test]
fn html_strikethrough_via_style() {
    let doc = html_to_document(r#"<span style="text-decoration:line-through">weg</span>"#);
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![Inline::Strike(vec![text("weg")])])]
    );
}

#[test]
fn html_collapses_whitespace() {
    let doc = html_to_document("<p>viel    raum\n   hier</p>");
    assert_eq!(
        doc.blocks,
        vec![Block::Paragraph(vec![text("viel raum hier")])]
    );
}

#[test]
fn html_entities() {
    let doc = html_to_document("<p>a &amp; b &lt;c&gt; &#39;d&#39; &nbsp;e</p>");
    let Block::Paragraph(inl) = &doc.blocks[0] else {
        panic!();
    };
    let joined: String = inl
        .iter()
        .map(|i| match i {
            Inline::Text(t) => t.clone(),
            _ => String::new(),
        })
        .collect();
    assert_eq!(joined, "a & b <c> 'd' e");
}

#[test]
fn html_ignores_script_style() {
    let doc = html_to_document("<style>.x{color:red}</style><p>text</p><script>evil()</script>");
    assert_eq!(doc.blocks, vec![Block::Paragraph(vec![text("text")])]);
}

#[test]
fn html_to_markup_smoke() {
    let md = html_to_markup("<p><b>Hallo</b> <a href=\"https://x.de\">Welt</a></p><ul><li>a</li></ul>");
    // Muss gültiges Markup ergeben, das dieselbe Struktur zurückparst.
    let reparsed = parse(&md);
    assert!(matches!(reparsed.blocks[0], Block::Paragraph(_)));
    assert!(reparsed.blocks.iter().any(|b| matches!(b, Block::List(_))));
}

#[test]
fn html_malformed_does_not_panic() {
    let _ = html_to_document("<p>unclosed <b>bold <i>and italic</p> <div><span>x");
    let _ = html_to_document("<<<>>> <a href= ><b");
    let _ = html_to_document("");
}
