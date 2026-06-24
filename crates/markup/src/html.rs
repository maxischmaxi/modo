//! HTML → [`Document`] — der Konverter für eingefügten Rich-Text.
//!
//! Beim Einfügen aus Browsern, Google Docs, Word oder Slack liegt im Clipboard
//! eine `text/html`-Variante. Dieser Modul übersetzt sie „so gut es geht" in
//! unser Format: ein toleranter Tokenizer (verzeiht ungeschlossene Tags und
//! Müll), ein Stack-basierter Tree-Builder und ein Mapping der gängigen
//! Block-/Inline-Elemente samt Inline-`style`-Heuristiken (font-weight,
//! font-style, text-decoration) — so wie sie Office-Suites gern statt `<b>`/`<i>`
//! verwenden.

use crate::model::{Block, Document, Inline, ListBlock, ListItem};
use crate::serialize::serialize;

/// HTML → [`Document`].
#[must_use]
pub fn html_to_document(html: &str) -> Document {
    let tokens = tokenize(html);
    let root = build_tree(tokens);
    let mut blocks = convert_blocks(&root, false);
    blocks.retain(|b| !is_empty_block(b));
    Document { blocks }
}

/// HTML → kanonisches modo-Markup (Komfort-Wrapper für die Paste-Pipeline).
#[must_use]
pub fn html_to_markup(html: &str) -> String {
    serialize(&html_to_document(html))
}

// --- Tokenizer ---

enum Token {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End {
        name: String,
    },
    Text(String),
}

fn tokenize(html: &str) -> Vec<Token> {
    let chars: Vec<char> = html.chars().collect();
    let n = chars.len();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < n {
        if chars[i] == '<' {
            if starts_with(&chars, i, "<!--") {
                i = find_seq(&chars, i + 4, "-->").map_or(n, |p| p + 3);
                continue;
            }
            if chars.get(i + 1) == Some(&'!') || chars.get(i + 1) == Some(&'?') {
                i = find_char(&chars, i + 1, '>').map_or(n, |p| p + 1);
                continue;
            }
            if chars.get(i + 1) == Some(&'/') {
                let mut j = i + 2;
                let mut name = String::new();
                while j < n && chars[j] != '>' {
                    name.push(chars[j]);
                    j += 1;
                }
                tokens.push(Token::End {
                    name: name.trim().to_ascii_lowercase(),
                });
                i = if j < n { j + 1 } else { n };
                continue;
            }
            if chars.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
                let (tok, next) = parse_start_tag(&chars, i);
                tokens.push(tok);
                i = next;
                continue;
            }
            // einzelnes '<' → wörtlich
            tokens.push(Token::Text("<".to_string()));
            i += 1;
            continue;
        }
        let mut text = String::new();
        while i < n && chars[i] != '<' {
            text.push(chars[i]);
            i += 1;
        }
        if !text.is_empty() {
            tokens.push(Token::Text(decode_entities(&text)));
        }
    }
    tokens
}

fn parse_start_tag(chars: &[char], start: usize) -> (Token, usize) {
    let n = chars.len();
    let mut j = start + 1;
    let mut name = String::new();
    while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == ':') {
        name.push(chars[j]);
        j += 1;
    }
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    loop {
        while j < n && chars[j].is_whitespace() {
            j += 1;
        }
        match chars.get(j) {
            None => break,
            Some('>') => {
                j += 1;
                break;
            }
            Some('/') => {
                self_closing = true;
                j += 1;
                continue;
            }
            _ => {}
        }
        let mut an = String::new();
        while j < n && !chars[j].is_whitespace() && !matches!(chars[j], '=' | '>' | '/') {
            an.push(chars[j]);
            j += 1;
        }
        while j < n && chars[j].is_whitespace() {
            j += 1;
        }
        let mut av = String::new();
        if chars.get(j) == Some(&'=') {
            j += 1;
            while j < n && chars[j].is_whitespace() {
                j += 1;
            }
            if matches!(chars.get(j), Some('"') | Some('\'')) {
                let q = chars[j];
                j += 1;
                while j < n && chars[j] != q {
                    av.push(chars[j]);
                    j += 1;
                }
                if j < n {
                    j += 1;
                }
            } else {
                while j < n && !chars[j].is_whitespace() && chars[j] != '>' {
                    av.push(chars[j]);
                    j += 1;
                }
            }
        }
        if !an.is_empty() {
            attrs.push((an.to_ascii_lowercase(), decode_entities(&av)));
        }
    }
    (
        Token::Start {
            name: name.to_ascii_lowercase(),
            attrs,
            self_closing,
        },
        j,
    )
}

fn starts_with(chars: &[char], at: usize, needle: &str) -> bool {
    let nch: Vec<char> = needle.chars().collect();
    at + nch.len() <= chars.len() && chars[at..at + nch.len()] == nch[..]
}

fn find_char(chars: &[char], from: usize, c: char) -> Option<usize> {
    (from..chars.len()).find(|&k| chars[k] == c)
}

fn find_seq(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let nch: Vec<char> = needle.chars().collect();
    if nch.is_empty() || from >= chars.len() {
        return None;
    }
    (from..=chars.len().saturating_sub(nch.len())).find(|&k| chars[k..k + nch.len()] == nch[..])
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < n {
        if chars[i] == '&' {
            if let Some(semi) = (i + 1..(i + 12).min(n)).find(|&k| chars[k] == ';') {
                let ent: String = chars[i + 1..semi].iter().collect();
                if let Some(decoded) = decode_entity(&ent) {
                    out.push_str(&decoded);
                    i = semi + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn decode_entity(ent: &str) -> Option<String> {
    if let Some(num) = ent.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(String::from);
    }
    let c = match ent {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "rsquo" => '’',
        "lsquo" => '‘',
        "rdquo" => '”',
        "ldquo" => '“',
        "bull" => '•',
        "middot" => '·',
        _ => return None,
    };
    Some(c.to_string())
}

// --- Tree ---

enum Node {
    Element {
        name: String,
        attrs: Vec<(String, String)>,
        children: Vec<Node>,
    },
    Text(String),
}

struct Open {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "br" | "hr" | "img" | "input" | "meta" | "link" | "col" | "area" | "base" | "source"
            | "wbr" | "embed" | "param" | "track"
    )
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "ul" | "ol" | "li"
            | "blockquote" | "pre" | "hr"
            | "table" | "thead" | "tbody" | "tr" | "td" | "th"
            | "section" | "article" | "header" | "footer" | "main" | "aside"
            | "figure" | "figcaption" | "dl" | "dt" | "dd"
    )
}

fn build_tree(tokens: Vec<Token>) -> Vec<Node> {
    let mut stack: Vec<Open> = vec![Open {
        name: "#root".to_string(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];
    let close_top = |stack: &mut Vec<Open>| {
        if stack.len() <= 1 {
            return;
        }
        let top = stack.pop().unwrap();
        let node = Node::Element {
            name: top.name,
            attrs: top.attrs,
            children: top.children,
        };
        stack.last_mut().unwrap().children.push(node);
    };

    for tok in tokens {
        match tok {
            Token::Text(t) => stack.last_mut().unwrap().children.push(Node::Text(t)),
            Token::Start {
                name,
                attrs,
                self_closing,
            } => {
                if is_void(&name) || self_closing {
                    stack.last_mut().unwrap().children.push(Node::Element {
                        name,
                        attrs,
                        children: Vec::new(),
                    });
                    continue;
                }
                // implizites Schließen: <p> vor neuem Block, <li> vor neuem <li>.
                let top = &stack.last().unwrap().name;
                if (is_block(&name) && top == "p") || (name == "li" && top == "li") {
                    close_top(&mut stack);
                }
                stack.push(Open {
                    name,
                    attrs,
                    children: Vec::new(),
                });
            }
            Token::End { name } => {
                if let Some(pos) = stack.iter().rposition(|o| o.name == name) {
                    if pos == 0 {
                        continue;
                    }
                    while stack.len() > pos {
                        close_top(&mut stack);
                    }
                }
            }
        }
    }
    while stack.len() > 1 {
        close_top(&mut stack);
    }
    stack.pop().map(|o| o.children).unwrap_or_default()
}

// --- DOM → Document ---

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn convert_blocks(nodes: &[Node], pre: bool) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut inline_buf: Vec<Inline> = Vec::new();

    for node in nodes {
        match node {
            Node::Text(t) => push_text(&mut inline_buf, t, pre),
            Node::Element {
                name,
                attrs,
                children,
            } => {
                if is_ignored(name) {
                    continue;
                }
                if !is_block(name) {
                    inline_buf.extend(convert_inline_element(name, attrs, children, pre));
                    continue;
                }
                flush_paragraph(&mut inline_buf, &mut blocks);
                match name.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let level = name[1..].parse::<u8>().unwrap_or(1).min(3);
                        blocks.push(Block::Heading {
                            level,
                            content: trim_inlines(convert_inlines(children, pre)),
                        });
                    }
                    "pre" => blocks.push(Block::CodeBlock {
                        lang: None,
                        code: text_content(children).trim_matches('\n').to_string(),
                    }),
                    "blockquote" => blocks.push(Block::Quote(convert_blocks(children, pre))),
                    "ul" => blocks.push(Block::List(convert_list(children, false, 1))),
                    "ol" => {
                        let start = attr(attrs, "start")
                            .and_then(|s| s.trim().parse().ok())
                            .unwrap_or(1);
                        blocks.push(Block::List(convert_list(children, true, start)));
                    }
                    "hr" => blocks.push(Block::Divider),
                    _ => blocks.extend(convert_blocks(children, pre)),
                }
            }
        }
    }
    flush_paragraph(&mut inline_buf, &mut blocks);
    blocks
}

fn flush_paragraph(inline_buf: &mut Vec<Inline>, blocks: &mut Vec<Block>) {
    let trimmed = trim_inlines(std::mem::take(inline_buf));
    if !trimmed.is_empty() {
        blocks.push(Block::Paragraph(trimmed));
    }
}

fn convert_list(nodes: &[Node], ordered: bool, start: u64) -> ListBlock {
    let mut items = Vec::new();
    for node in nodes {
        if let Node::Element { name, children, .. } = node {
            if name == "li" {
                let mut item_blocks = convert_blocks(children, false);
                if item_blocks.is_empty() {
                    item_blocks.push(Block::Paragraph(Vec::new()));
                }
                items.push(ListItem {
                    blocks: item_blocks,
                });
            }
        }
    }
    ListBlock {
        ordered,
        start,
        items,
    }
}

fn convert_inlines(nodes: &[Node], pre: bool) -> Vec<Inline> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            Node::Text(t) => push_text(&mut out, t, pre),
            Node::Element {
                name,
                attrs,
                children,
            } => {
                if is_ignored(name) {
                    continue;
                }
                out.extend(convert_inline_element(name, attrs, children, pre));
            }
        }
    }
    out
}

fn is_ignored(name: &str) -> bool {
    matches!(
        name,
        "script" | "style" | "head" | "title" | "noscript" | "template" | "svg" | "math"
            | "iframe" | "object"
    )
}

fn convert_inline_element(
    name: &str,
    attrs: &[(String, String)],
    children: &[Node],
    pre: bool,
) -> Vec<Inline> {
    match name {
        "br" => vec![Inline::SoftBreak],
        "wbr" | "img" | "input" | "meta" | "link" => Vec::new(),
        "code" | "tt" | "kbd" | "samp" => {
            // Inline-Code innerhalb von <pre> wird vom pre-Pfad als Text behandelt.
            vec![Inline::Code(text_content(children))]
        }
        "a" => {
            let href = attr(attrs, "href").unwrap_or("").trim().to_string();
            let content = convert_inlines(children, pre);
            if href.is_empty() {
                content
            } else {
                vec![Inline::Link { href, content }]
            }
        }
        "strong" | "b" => styled(attrs, convert_inlines(children, pre), Some(true), None, None),
        "em" | "i" | "cite" | "var" => {
            styled(attrs, convert_inlines(children, pre), None, Some(true), None)
        }
        "s" | "strike" | "del" => {
            styled(attrs, convert_inlines(children, pre), None, None, Some(true))
        }
        "span" | "font" | "u" | "mark" | "small" | "sub" | "sup" | "label" | "abbr" => {
            styled(attrs, convert_inlines(children, pre), None, None, None)
        }
        _ => convert_inlines(children, pre),
    }
}

/// Wickelt `inner` gemäß Tag-Default und Inline-`style` in Stark/Kursiv/Strike.
fn styled(
    attrs: &[(String, String)],
    inner: Vec<Inline>,
    force_bold: Option<bool>,
    force_italic: Option<bool>,
    force_strike: Option<bool>,
) -> Vec<Inline> {
    let style = attr(attrs, "style").unwrap_or_default().to_ascii_lowercase();
    let mut bold = force_bold.unwrap_or(false);
    let mut italic = force_italic.unwrap_or(false);
    let mut strike = force_strike.unwrap_or(false);

    if let Some(w) = style_value(&style, "font-weight") {
        bold = matches!(w.as_str(), "bold" | "bolder" | "600" | "700" | "800" | "900");
    }
    if let Some(v) = style_value(&style, "font-style") {
        italic = v == "italic" || v == "oblique";
    }
    if let Some(v) = style_value(&style, "text-decoration") {
        strike = v.contains("line-through");
    } else if let Some(v) = style_value(&style, "text-decoration-line") {
        strike = v.contains("line-through");
    }

    if inner.is_empty() {
        return inner;
    }
    let mut node = inner;
    if strike {
        node = vec![Inline::Strike(node)];
    }
    if italic {
        node = vec![Inline::Emphasis(node)];
    }
    if bold {
        node = vec![Inline::Strong(node)];
    }
    node
}

fn style_value(style: &str, prop: &str) -> Option<String> {
    for decl in style.split(';') {
        let mut parts = decl.splitn(2, ':');
        let key = parts.next()?.trim();
        if key == prop {
            return Some(parts.next().unwrap_or("").trim().to_string());
        }
    }
    None
}

/// Sammelt den reinen Textinhalt (für `<pre>`/`<code>`, Whitespace bleibt erhalten).
fn text_content(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Element { name, children, .. } => {
                if name == "br" {
                    out.push('\n');
                } else {
                    out.push_str(&text_content(children));
                }
            }
        }
    }
    out
}

/// Hängt Text an den Inline-Puffer; außerhalb von `<pre>` werden Whitespace-Läufe
/// (inkl. Zeilenumbrüchen) zu einem einzelnen Leerzeichen kollabiert.
fn push_text(buf: &mut Vec<Inline>, t: &str, pre: bool) {
    if pre {
        if !t.is_empty() {
            buf.push(Inline::Text(t.to_string()));
        }
        return;
    }
    let mut collapsed = String::with_capacity(t.len());
    let mut last_ws = false;
    for c in t.chars() {
        let ws = c.is_whitespace() || c == '\u{00a0}';
        if ws {
            if !last_ws {
                collapsed.push(' ');
            }
            last_ws = true;
        } else {
            collapsed.push(c);
            last_ws = false;
        }
    }
    if !collapsed.is_empty() {
        buf.push(Inline::Text(collapsed));
    }
}

/// Entfernt führende/abschließende Leer-Inlines und kappt Randleerzeichen.
fn trim_inlines(mut inlines: Vec<Inline>) -> Vec<Inline> {
    let is_blank = |inl: &Inline| match inl {
        Inline::Text(t) => t.trim().is_empty(),
        Inline::SoftBreak => true,
        _ => false,
    };
    while inlines.first().is_some_and(is_blank) {
        inlines.remove(0);
    }
    while inlines.last().is_some_and(is_blank) {
        inlines.pop();
    }
    if let Some(Inline::Text(t)) = inlines.first_mut() {
        *t = t.trim_start().to_string();
    }
    if let Some(Inline::Text(t)) = inlines.last_mut() {
        *t = t.trim_end().to_string();
    }
    inlines
}

fn is_empty_block(b: &Block) -> bool {
    match b {
        Block::Paragraph(inl) => inl.is_empty(),
        _ => false,
    }
}
