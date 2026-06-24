//! Parser: modo-Markup-Text → [`Document`].
//!
//! Ein bewusst toleranter CommonMark-**Subset**: alles, was nicht als Markup
//! erkannt wird, bleibt wörtlicher Text. Der Parser kann auf keiner Eingabe
//! paniken und terminiert immer (jeder Zweig schreitet voran oder bricht ab).

use crate::model::{Block, Document, Inline, ListBlock, ListItem};

/// Parst modo-Markup zu einem [`Document`].
#[must_use]
pub fn parse(input: &str) -> Document {
    // Zeilenenden vereinheitlichen, Tabs zu 4 Leerzeichen (hält Byte-Offset ==
    // Spalten-Offset und damit das Slicing der Einrückung gültig).
    let normalized = input
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ");
    let lines: Vec<&str> = normalized.split('\n').collect();
    Document {
        blocks: parse_blocks(&lines),
    }
}

fn parse_blocks(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }

        // Fenced Code-Block (``` oder ~~~).
        if let Some((fence_char, fence_len, lang)) = parse_fence(line) {
            i += 1;
            let mut code_lines: Vec<&str> = Vec::new();
            while i < lines.len() {
                if is_closing_fence(lines[i], fence_char, fence_len) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(Block::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        let t = line.trim_start();

        // Trennlinie.
        if is_divider(line) {
            blocks.push(Block::Divider);
            i += 1;
            continue;
        }

        // Überschrift.
        if let Some((level, content)) = parse_heading(t) {
            blocks.push(Block::Heading {
                level,
                content: parse_inlines(content),
            });
            i += 1;
            continue;
        }

        // Zitatblock.
        if t.starts_with('>') {
            let mut inner: Vec<String> = Vec::new();
            while i < lines.len() {
                let l = lines[i];
                if l.trim().is_empty() {
                    break;
                }
                let lt = l.trim_start();
                if let Some(after) = lt.strip_prefix('>') {
                    inner.push(after.strip_prefix(' ').unwrap_or(after).to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            let refs: Vec<&str> = inner.iter().map(String::as_str).collect();
            blocks.push(Block::Quote(parse_blocks(&refs)));
            continue;
        }

        // Liste.
        if line_is_list_item(line).is_some() {
            let (list, next) = parse_list(lines, i);
            blocks.push(Block::List(list));
            i = next;
            continue;
        }

        // Absatz: Folgezeilen bis zur Leerzeile oder zum nächsten Blockanfang.
        let mut para: Vec<&str> = Vec::new();
        while i < lines.len() {
            let l = lines[i];
            if l.trim().is_empty() {
                break;
            }
            let lt = l.trim_start();
            if parse_fence(l).is_some()
                || is_divider(l)
                || parse_heading(lt).is_some()
                || lt.starts_with('>')
                || line_is_list_item(l).is_some()
            {
                break;
            }
            para.push(l.trim());
            i += 1;
        }
        let mut inl: Vec<Inline> = Vec::new();
        for (k, pl) in para.iter().enumerate() {
            if k > 0 {
                inl.push(Inline::SoftBreak);
            }
            inl.extend(parse_inlines(pl));
        }
        if !inl.is_empty() {
            blocks.push(Block::Paragraph(inl));
        }
    }
    blocks
}

// --- Blockerkennung ---

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|b| *b == b' ').count()
}

/// `Some((fence_char, len, lang))`, wenn die Zeile einen Code-Fence öffnet.
fn parse_fence(line: &str) -> Option<(char, usize, Option<String>)> {
    let t = line.trim_start();
    let fc = t.chars().next()?;
    if fc != '`' && fc != '~' {
        return None;
    }
    let len = t.chars().take_while(|c| *c == fc).count();
    if len < 3 {
        return None;
    }
    let rest = t[len..].trim();
    // Backtick-Fence-Info darf kein weiteres Backtick enthalten (CommonMark).
    if fc == '`' && rest.contains('`') {
        return None;
    }
    let lang = if rest.is_empty() {
        None
    } else {
        Some(rest.split_whitespace().next().unwrap_or(rest).to_string())
    };
    Some((fc, len, lang))
}

fn is_closing_fence(line: &str, fence_char: char, fence_len: usize) -> bool {
    let t = line.trim();
    !t.is_empty()
        && t.chars().all(|c| c == fence_char)
        && t.chars().count() >= fence_len
}

fn is_divider(line: &str) -> bool {
    let t: String = line.trim().chars().filter(|c| !c.is_whitespace()).collect();
    if t.chars().count() < 3 {
        return false;
    }
    let first = t.chars().next().unwrap();
    (first == '-' || first == '*' || first == '_') && t.chars().all(|c| c == first)
}

fn parse_heading(t: &str) -> Option<(u8, &str)> {
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &t[hashes..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    let content = rest.trim().trim_end_matches('#').trim_end();
    let level = hashes.min(3) as u8;
    Some((level, content))
}

#[derive(Clone, Copy)]
struct ListMarker {
    indent: usize,
    ordered: bool,
    number: u64,
    /// Byte-Offset, an dem der Eintragsinhalt beginnt.
    content_col: usize,
}

fn line_is_list_item(line: &str) -> Option<ListMarker> {
    let indent = leading_spaces(line);
    let rest = &line[indent..];
    for bullet in ["- ", "* ", "+ "] {
        if rest.starts_with(bullet) {
            return Some(ListMarker {
                indent,
                ordered: false,
                number: 1,
                content_col: indent + 2,
            });
        }
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let after = &rest[digits..];
        if after.starts_with(". ") || after.starts_with(") ") {
            let number = rest[..digits].parse().unwrap_or(1);
            return Some(ListMarker {
                indent,
                ordered: true,
                number,
                content_col: indent + digits + 2,
            });
        }
    }
    None
}

fn parse_list(lines: &[&str], start: usize) -> (ListBlock, usize) {
    let first = line_is_list_item(lines[start]).expect("Aufrufer prüft Listenanfang");
    let base_indent = first.indent;
    let ordered = first.ordered;
    let list_start = first.number;
    let mut items: Vec<ListItem> = Vec::new();
    let mut i = start;

    while i < lines.len() {
        let marker = match line_is_list_item(lines[i]) {
            Some(m) if m.indent == base_indent && m.ordered == ordered => m,
            _ => break,
        };
        let mut item_lines: Vec<String> = vec![lines[i][marker.content_col..].to_string()];
        i += 1;

        while i < lines.len() {
            let nl = lines[i];
            if nl.trim().is_empty() {
                // Leere Zeile: gehört nur zum Eintrag, wenn danach eingerückter,
                // nicht-geschwisterlicher Inhalt folgt (lockere Liste).
                let mut k = i;
                while k < lines.len() && lines[k].trim().is_empty() {
                    k += 1;
                }
                if k < lines.len()
                    && leading_spaces(lines[k]) >= marker.content_col
                    && !matches!(line_is_list_item(lines[k]), Some(m) if m.indent == base_indent)
                {
                    for _ in i..k {
                        item_lines.push(String::new());
                    }
                    i = k;
                    continue;
                }
                break;
            }
            if matches!(line_is_list_item(nl), Some(m) if m.indent == base_indent && m.ordered == ordered)
            {
                break; // nächster Geschwister-Eintrag
            }
            let indent_nl = leading_spaces(nl);
            let nested = line_is_list_item(nl).is_some_and(|m| m.indent > base_indent);
            if indent_nl >= marker.content_col || nested {
                let strip = marker.content_col.min(indent_nl);
                item_lines.push(nl[strip..].to_string());
                i += 1;
            } else {
                break; // ausgerückt → Liste endet
            }
        }

        let refs: Vec<&str> = item_lines.iter().map(String::as_str).collect();
        items.push(ListItem {
            blocks: parse_blocks(&refs),
        });
    }

    (
        ListBlock {
            ordered,
            start: list_start,
            items,
        },
        i,
    )
}

// --- Inline-Parser ---

/// Parst eine einzelne Zeile (ohne Zeilenumbrüche) zu Inline-Elementen.
///
/// Zweistufig wie in CommonMark: erst Tokenisierung in Text-/Code-/Link- und
/// **Delimiter-Knoten**, dann Auflösung der Emphasis-Delimiter über einen
/// Stack — das matcht verschachtelte `*…**…**…*` korrekt.
#[must_use]
pub fn parse_inlines(s: &str) -> Vec<Inline> {
    let chars: Vec<char> = s.chars().collect();
    parse_inline_range(&chars)
}

/// Zwischenknoten der Inline-Tokenisierung.
enum Node {
    /// Bereits fertiger Inline (Text/Code/Link/Autolink).
    Inl(Inline),
    /// Roher Textlauf (wird am Ende ggf. zu [`Inline::Text`]).
    Text(String),
    /// Ein Lauf aus Emphasis-Markern (`*`, `_`, `~`).
    Delim {
        marker: char,
        count: usize,
        can_open: bool,
        can_close: bool,
    },
}

fn parse_inline_range(chars: &[char]) -> Vec<Inline> {
    resolve_emphasis(tokenize_inline(chars))
}

fn tokenize_inline(chars: &[char]) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut text = String::new();
    let n = chars.len();
    let mut i = 0;

    while i < n {
        let c = chars[i];
        match c {
            '\\' if i + 1 < n && chars[i + 1].is_ascii_punctuation() => {
                text.push(chars[i + 1]);
                i += 2;
            }
            '`' => {
                let len = run_len(chars, i, '`');
                if let Some(close) = find_run(chars, i + len, '`', len) {
                    push_text_node(&mut text, &mut nodes);
                    let inner: String = chars[i + len..close].iter().collect();
                    nodes.push(Node::Inl(Inline::Code(trim_code_span(&inner))));
                    i = close + len;
                } else {
                    for _ in 0..len {
                        text.push('`');
                    }
                    i += len;
                }
            }
            '[' => {
                if let Some((label_end, href, end)) = parse_link(chars, i) {
                    push_text_node(&mut text, &mut nodes);
                    let content = parse_inline_range(&chars[i + 1..label_end]);
                    nodes.push(Node::Inl(Inline::Link { href, content }));
                    i = end;
                } else {
                    text.push('[');
                    i += 1;
                }
            }
            '<' => {
                if let Some((href, label, end)) = parse_autolink_angle(chars, i) {
                    push_text_node(&mut text, &mut nodes);
                    nodes.push(Node::Inl(Inline::Link {
                        href,
                        content: vec![Inline::Text(label)],
                    }));
                    i = end;
                } else {
                    text.push('<');
                    i += 1;
                }
            }
            '*' | '_' | '~' => {
                let count = run_len(chars, i, c);
                let prev = (i > 0).then(|| chars[i - 1]);
                let next = chars.get(i + count).copied();
                let (left, right) = flanking(prev, next);
                let (can_open, can_close) = if c == '_' {
                    (
                        left && (!right || prev.is_some_and(is_punct)),
                        right && (!left || next.is_some_and(is_punct)),
                    )
                } else {
                    (left, right)
                };
                push_text_node(&mut text, &mut nodes);
                nodes.push(Node::Delim {
                    marker: c,
                    count,
                    can_open,
                    can_close,
                });
                i += count;
            }
            'h' | 'H' | 'w' | 'W' if i == 0 || !chars[i - 1].is_alphanumeric() => {
                if let Some((href, label, end)) = parse_bare_autolink(chars, i) {
                    push_text_node(&mut text, &mut nodes);
                    nodes.push(Node::Inl(Inline::Link {
                        href,
                        content: vec![Inline::Text(label)],
                    }));
                    i = end;
                } else {
                    text.push(c);
                    i += 1;
                }
            }
            _ => {
                text.push(c);
                i += 1;
            }
        }
    }
    push_text_node(&mut text, &mut nodes);
    nodes
}

fn push_text_node(text: &mut String, nodes: &mut Vec<Node>) {
    if !text.is_empty() {
        nodes.push(Node::Text(std::mem::take(text)));
    }
}

/// Ein Delimiter-Lauf ist „links-flankierend", wenn er nicht von Whitespace
/// gefolgt wird (und, bei Satzzeichen-Nachbarschaft, von Whitespace/Satzzeichen
/// vorausgegangen wird) — und spiegelbildlich „rechts-flankierend".
fn flanking(prev: Option<char>, next: Option<char>) -> (bool, bool) {
    let prev_ws = prev.is_none_or(char::is_whitespace);
    let next_ws = next.is_none_or(char::is_whitespace);
    let prev_punct = prev.is_some_and(is_punct);
    let next_punct = next.is_some_and(is_punct);
    let left = !next_ws && (!next_punct || prev_ws || prev_punct);
    let right = !prev_ws && (!prev_punct || next_ws || next_punct);
    (left, right)
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
}

/// Löst die Emphasis-Delimiter auf (vereinfachter CommonMark-Algorithmus):
/// jeder Closer wird mit dem nächstgelegenen passenden Opener verbunden,
/// innen vor außen.
fn resolve_emphasis(mut nodes: Vec<Node>) -> Vec<Inline> {
    let mut pos = 0;
    while pos < nodes.len() {
        let (marker, ccount) = match &nodes[pos] {
            Node::Delim {
                marker,
                count,
                can_close: true,
                ..
            } => (*marker, *count),
            _ => {
                pos += 1;
                continue;
            }
        };

        // passenden Opener rückwärts suchen
        let mut opener = None;
        let mut k = pos;
        while k > 0 {
            k -= 1;
            if let Node::Delim {
                marker: m,
                count,
                can_open: true,
                ..
            } = &nodes[k]
            {
                if *m == marker && *count > 0 {
                    opener = Some(k);
                    break;
                }
            }
        }
        let Some(o) = opener else {
            pos += 1;
            continue;
        };
        let ocount = match &nodes[o] {
            Node::Delim { count, .. } => *count,
            _ => unreachable!(),
        };

        let use_count = if marker == '~' {
            if ocount >= 2 && ccount >= 2 {
                2
            } else {
                pos += 1;
                continue;
            }
        } else if ocount >= 2 && ccount >= 2 {
            2
        } else {
            1
        };

        let inner_nodes: Vec<Node> = nodes.drain(o + 1..pos).collect();
        // nun: nodes[o] = Opener, nodes[o+1] = Closer
        let inner = nodes_to_inlines(inner_nodes);
        let wrapped = wrap_emph(marker, use_count, inner);
        if let Node::Delim { count, .. } = &mut nodes[o] {
            *count -= use_count;
        }
        if let Node::Delim { count, .. } = &mut nodes[o + 1] {
            *count -= use_count;
        }
        nodes.insert(o + 1, Node::Inl(wrapped));
        // jetzt: o = Opener, o+1 = Wrapped, o+2 = Closer
        if matches!(nodes[o + 2], Node::Delim { count: 0, .. }) {
            nodes.remove(o + 2);
        }
        if matches!(nodes[o], Node::Delim { count: 0, .. }) {
            nodes.remove(o);
        }
        // beim Opener weitersuchen (äußere Paare können nun matchen)
        pos = o;
    }
    nodes_to_inlines(nodes)
}

fn wrap_emph(marker: char, use_count: usize, inner: Vec<Inline>) -> Inline {
    if marker == '~' {
        Inline::Strike(inner)
    } else if use_count >= 2 {
        Inline::Strong(inner)
    } else {
        Inline::Emphasis(inner)
    }
}

fn nodes_to_inlines(nodes: Vec<Node>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for node in nodes {
        match node {
            Node::Text(t) => push_merged_text(&mut out, &t),
            Node::Inl(inl) => out.push(inl),
            Node::Delim { marker, count, .. } => {
                let lit: String = std::iter::repeat_n(marker, count).collect();
                push_merged_text(&mut out, &lit);
            }
        }
    }
    out
}

fn push_merged_text(out: &mut Vec<Inline>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(Inline::Text(last)) = out.last_mut() {
        last.push_str(s);
    } else {
        out.push(Inline::Text(s.to_string()));
    }
}

fn run_len(chars: &[char], start: usize, marker: char) -> usize {
    chars[start..].iter().take_while(|&&c| c == marker).count()
}

/// Findet ab `from` einen Lauf aus `marker` der Länge `>= len`; gibt dessen
/// Startindex zurück.
fn find_run(chars: &[char], from: usize, marker: char, len: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = from;
    while j < n {
        if chars[j] == marker {
            let run = run_len(chars, j, marker);
            if run >= len {
                return Some(j);
            }
            j += run;
        } else {
            j += 1;
        }
    }
    None
}

fn trim_code_span(s: &str) -> String {
    // Genau ein umschließendes Leerzeichen entfernen (CommonMark), wenn der Inhalt
    // nicht nur aus Leerzeichen besteht.
    if s.len() >= 2 && s.starts_with(' ') && s.ends_with(' ') && !s.trim().is_empty() {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

/// `[label](href)` ab `i` (chars[i] == '['). Rückgabe: (Index des `]`, href,
/// Index nach `)`).
fn parse_link(chars: &[char], i: usize) -> Option<(usize, String, usize)> {
    let n = chars.len();
    // passendes ] auf Tiefe 0 finden
    let mut depth = 0i32;
    let mut j = i + 1;
    let mut rbracket = None;
    while j < n {
        match chars[j] {
            '\\' if j + 1 < n => j += 2,
            '[' => {
                depth += 1;
                j += 1;
            }
            ']' => {
                if depth == 0 {
                    rbracket = Some(j);
                    break;
                }
                depth -= 1;
                j += 1;
            }
            _ => j += 1,
        }
    }
    let rbracket = rbracket?;
    if chars.get(rbracket + 1) != Some(&'(') {
        return None;
    }
    // passendes ) finden
    let mut k = rbracket + 2;
    let mut pdepth = 0i32;
    let mut rparen = None;
    while k < n {
        match chars[k] {
            '\\' if k + 1 < n => k += 2,
            '(' => {
                pdepth += 1;
                k += 1;
            }
            ')' => {
                if pdepth == 0 {
                    rparen = Some(k);
                    break;
                }
                pdepth -= 1;
                k += 1;
            }
            _ => k += 1,
        }
    }
    let rparen = rparen?;
    let raw: String = chars[rbracket + 2..rparen].iter().collect();
    let href = clean_href(&raw);
    if href.is_empty() {
        return None;
    }
    Some((rbracket, href, rparen + 1))
}

fn clean_href(raw: &str) -> String {
    let t = raw.trim();
    // optionalen Titel (... "Titel") abtrennen
    let t = t.split_whitespace().next().unwrap_or(t);
    t.trim_start_matches('<').trim_end_matches('>').to_string()
}

/// `<scheme:...>` oder `<a@b.c>` ab `i` (chars[i] == '<').
fn parse_autolink_angle(chars: &[char], i: usize) -> Option<(String, String, usize)> {
    let n = chars.len();
    let mut j = i + 1;
    while j < n && chars[j] != '>' && !chars[j].is_whitespace() {
        j += 1;
    }
    if j >= n || chars[j] != '>' {
        return None;
    }
    let inner: String = chars[i + 1..j].iter().collect();
    if inner.contains("://") {
        Some((inner.clone(), inner, j + 1))
    } else if inner.contains('@') && inner.contains('.') && !inner.contains(' ') {
        Some((format!("mailto:{inner}"), inner, j + 1))
    } else {
        None
    }
}

/// Nackter Autolink (`http://…`, `https://…`, `www.…`) ab `i`.
fn parse_bare_autolink(chars: &[char], i: usize) -> Option<(String, String, usize)> {
    let n = chars.len();
    let is_www = starts_with_ci(chars, i, "www.");
    let scheme_len = if starts_with_ci(chars, i, "https://") {
        8
    } else if starts_with_ci(chars, i, "http://") {
        7
    } else if is_www {
        0
    } else {
        return None;
    };
    let mut j = i + scheme_len.max(4 * usize::from(is_www));
    while j < n && !chars[j].is_whitespace() && chars[j] != '<' && chars[j] != '>' {
        j += 1;
    }
    // Nachgestellte Satzzeichen abtrennen; eine `)` nur, wenn keine `(` enthalten ist.
    while j > i {
        let last = chars[j - 1];
        let strip = matches!(last, '.' | ',' | '!' | '?' | ':' | ';' | '"' | '\'')
            || (last == ')' && !chars[i..j].contains(&'('));
        if strip {
            j -= 1;
        } else {
            break;
        }
    }
    let label: String = chars[i..j].iter().collect();
    // Mindestens ein Punkt im Hostteil verlangen.
    if !label[scheme_len.min(label.len())..].contains('.') {
        return None;
    }
    let href = if is_www {
        format!("http://{label}")
    } else {
        label.clone()
    };
    Some((href, label, j))
}

fn starts_with_ci(chars: &[char], at: usize, needle: &str) -> bool {
    let nch: Vec<char> = needle.chars().collect();
    if at + nch.len() > chars.len() {
        return false;
    }
    chars[at..at + nch.len()]
        .iter()
        .zip(&nch)
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
}
