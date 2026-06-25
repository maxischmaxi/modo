//! Rich-Text-Layout & -Rendering der Chat-Nachrichten.
//!
//! Übersetzt ein [`modo_markup::Document`] in ein vorab platziertes
//! [`MessageLayout`]: relative Zeichen-Operationen (gefüllte Rechtecke +
//! geshapte Inline-Blöcke) und klickbare Link-Regionen. Geshaped wird **einmal**
//! beim Aufbau (bzw. bei Breitenänderung); pro Frame wird nur noch geblittet —
//! genau das Cache-Muster des restlichen Text-Stacks.

use modo_markup::{Block, Document, Inline, ListBlock};

use crate::geometry::{Color, Rect};
use crate::highlight::Highlighter;
use crate::render::{InlineShaped, InlineSpan, Renderer, TextStyle};

/// Farb-/Größen-Theme für gerenderte Nachrichten.
#[derive(Debug, Clone, Copy)]
pub struct MsgTheme {
    pub font_size: f32,
    pub text: Color,
    pub muted: Color,
    pub link: Color,
    pub code_text: Color,
    pub code_bg: Color,
    pub code_border: Color,
    pub inline_code_bg: Color,
    pub quote_bar: Color,
    pub divider: Color,
}

/// Abstände (logische px).
const BLOCK_GAP: f32 = 6.0;
const CODE_PAD_X: f32 = 12.0;
const CODE_PAD_Y: f32 = 10.0;
/// Höhe der Code-Block-Kopfzeile (Sprach-Label links, Copy-Button rechts).
const CODE_HEADER_H: f32 = 24.0;
/// Abstand zwischen Kopfzeile und erster Code-Zeile.
const CODE_TEXT_TOP: f32 = 6.0;
/// Eckenradius des Code-Block-Hintergrunds.
const CODE_RADIUS: f32 = 8.0;
/// Größe des Copy-Buttons im Code-Block.
const COPY_BTN: f32 = 22.0;
const QUOTE_INDENT: f32 = 12.0;
const QUOTE_BAR_W: f32 = 3.0;
const LIST_INDENT: f32 = 22.0;
const LIST_MARKER_W: f32 = 20.0;

/// Eine Zeichen-Operation, relativ zum linken oberen Eck der Nachricht.
enum DrawOp {
    Rect { rect: Rect, color: Color },
    RoundRect { rect: Rect, radius: f32, color: Color },
    Inline {
        shaped: InlineShaped,
        x: f32,
        y: f32,
        default_color: Color,
    },
}

/// Eine klickbare Link-Region (relativ zum Nachrichtenursprung).
#[derive(Debug, Clone)]
pub struct LinkRegion {
    pub rect: Rect,
    pub href: String,
}

/// Ein Code-Block samt Copy-Button-Fläche (relativ zum Nachrichtenursprung) und
/// Rohtext zum Kopieren.
#[derive(Debug, Clone)]
pub struct CodeRegion {
    pub button: Rect,
    pub code: String,
}

/// Das fertig platzierte Layout einer Nachricht.
pub struct MessageLayout {
    /// Umbruchbreite, für die das Layout gebaut wurde (Staleness-Prüfung).
    pub wrap_w: f32,
    pub height: f32,
    ops: Vec<DrawOp>,
    links: Vec<LinkRegion>,
    code_regions: Vec<CodeRegion>,
}

impl MessageLayout {
    /// Zeichnet die Nachricht mit linker oberer Ecke bei `origin` (logische px).
    pub fn draw(&self, origin: (f32, f32), r: &mut dyn Renderer) {
        for op in &self.ops {
            match op {
                DrawOp::Rect { rect, color } => r.fill_rect(
                    Rect::new(origin.0 + rect.x, origin.1 + rect.y, rect.w, rect.h),
                    *color,
                ),
                DrawOp::RoundRect {
                    rect,
                    radius,
                    color,
                } => r.fill_round_rect(
                    Rect::new(origin.0 + rect.x, origin.1 + rect.y, rect.w, rect.h),
                    *radius,
                    *color,
                ),
                DrawOp::Inline {
                    shaped,
                    x,
                    y,
                    default_color,
                } => r.draw_shaped(shaped, (origin.0 + x, origin.1 + y), *default_color),
            }
        }
    }

    /// Die Code-Blöcke dieser Nachricht (für Copy-Buttons), relativ zum Ursprung.
    #[must_use]
    pub fn code_regions(&self) -> &[CodeRegion] {
        &self.code_regions
    }

    /// Liefert das Link-Ziel unter `point`, wenn die Nachricht bei `origin` liegt.
    #[must_use]
    pub fn link_at(&self, origin: (f32, f32), point: (f32, f32)) -> Option<&str> {
        self.links.iter().find_map(|lr| {
            let r = Rect::new(
                origin.0 + lr.rect.x,
                origin.1 + lr.rect.y,
                lr.rect.w,
                lr.rect.h,
            );
            r.contains(point.0, point.1).then_some(lr.href.as_str())
        })
    }
}

/// Misst die Höhe einer Nachricht, ohne das volle Layout zu behalten.
#[must_use]
pub fn measure_message(
    doc: &Document,
    wrap_w: f32,
    theme: &MsgTheme,
    highlighter: &Highlighter,
    r: &mut dyn Renderer,
) -> f32 {
    build_message(doc, wrap_w, theme, highlighter, r).height
}

/// Baut das vollständige Layout einer Nachricht.
#[must_use]
pub fn build_message(
    doc: &Document,
    wrap_w: f32,
    theme: &MsgTheme,
    highlighter: &Highlighter,
    r: &mut dyn Renderer,
) -> MessageLayout {
    let mut ctx = LayoutCtx {
        ops: Vec::new(),
        links: Vec::new(),
        code_regions: Vec::new(),
        theme: *theme,
        highlighter,
    };
    let y = ctx.layout_blocks(&doc.blocks, 0.0, wrap_w.max(8.0), 0.0, r);
    MessageLayout {
        wrap_w,
        height: y,
        ops: ctx.ops,
        links: ctx.links,
        code_regions: ctx.code_regions,
    }
}

struct LayoutCtx<'a> {
    ops: Vec<DrawOp>,
    links: Vec<LinkRegion>,
    code_regions: Vec<CodeRegion>,
    theme: MsgTheme,
    highlighter: &'a Highlighter,
}

impl LayoutCtx<'_> {
    /// Layoutet eine Folge von Blöcken ab `y` im Bereich `[x, x+avail_w]`.
    /// Gibt das neue `y` zurück.
    fn layout_blocks(
        &mut self,
        blocks: &[Block],
        x: f32,
        avail_w: f32,
        mut y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        for (i, block) in blocks.iter().enumerate() {
            if i > 0 {
                y += BLOCK_GAP;
            }
            y = self.layout_block(block, x, avail_w, y, r);
        }
        y
    }

    fn layout_block(
        &mut self,
        block: &Block,
        x: f32,
        avail_w: f32,
        y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        match block {
            Block::Paragraph(inl) => {
                self.layout_inline_block(inl, base_style(), self.theme.font_size, (x, avail_w), y, r)
            }
            Block::Heading { level, content } => {
                let size = self.theme.font_size + heading_bump(*level);
                let mut style = base_style();
                style.bold = true;
                self.layout_inline_block(content, style, size, (x, avail_w), y, r)
            }
            Block::CodeBlock { code, lang } => {
                self.layout_code_block(code, lang.as_deref(), x, avail_w, y, r)
            }
            Block::Quote(blocks) => self.layout_quote(blocks, x, avail_w, y, r),
            Block::List(list) => self.layout_list(list, x, avail_w, y, r),
            Block::Divider => {
                let mid = y + BLOCK_GAP;
                self.ops.push(DrawOp::Rect {
                    rect: Rect::new(x, mid, avail_w, 1.0),
                    color: self.theme.divider,
                });
                mid + 1.0 + BLOCK_GAP
            }
        }
    }

    /// Shapet `inlines` und legt einen Inline-Block ab. Gibt das neue `y` zurück.
    fn layout_inline_block(
        &mut self,
        inlines: &[Inline],
        base: TextStyle,
        size: f32,
        bounds: (f32, f32),
        y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        let (x, avail_w) = bounds;
        let mut spans: Vec<InlineSpan> = Vec::new();
        let mut hrefs: Vec<Option<String>> = Vec::new();
        flatten(inlines, base, &self.theme, None, &mut spans, &mut hrefs);
        if spans.is_empty() {
            return y;
        }
        let shaped = r.shape_inline(&spans, size, Some(avail_w));
        self.collect_links(&shaped, &hrefs, x, y);
        let h = shaped.height;
        self.ops.push(DrawOp::Inline {
            shaped,
            x,
            y,
            default_color: self.theme.text,
        });
        y + h
    }

    fn layout_code_block(
        &mut self,
        code: &str,
        lang: Option<&str>,
        x: f32,
        avail_w: f32,
        y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        let inner_w = (avail_w - CODE_PAD_X * 2.0).max(8.0);
        let plain = TextStyle {
            mono: true,
            color: Some(self.theme.code_text),
            ..Default::default()
        };

        // Mit erkannter Sprache: gefärbte Spans (syntect); sonst schlicht.
        let mut spans: Vec<InlineSpan> = Vec::new();
        match self.highlighter.highlight(code, lang) {
            Some(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        spans.push(InlineSpan::new("\n", plain));
                    }
                    for (text, color) in line {
                        spans.push(InlineSpan::new(
                            text.clone(),
                            TextStyle {
                                mono: true,
                                color: Some(*color),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            None => {
                let text = if code.is_empty() { " " } else { code };
                spans.push(InlineSpan::new(text, plain));
            }
        }
        if spans.is_empty() {
            spans.push(InlineSpan::new(" ", plain));
        }

        let shaped = r.shape_inline(&spans, self.theme.font_size, Some(inner_w));
        let text_top = CODE_HEADER_H + CODE_TEXT_TOP;
        let block_h = text_top + shaped.height + CODE_PAD_Y;
        let rect = Rect::new(x, y, avail_w, block_h);

        // 1px-Rahmen: außen in der Rahmenfarbe, darüber die Füllung 1px eingerückt.
        self.ops.push(DrawOp::RoundRect {
            rect,
            radius: CODE_RADIUS,
            color: self.theme.code_border,
        });
        self.ops.push(DrawOp::RoundRect {
            rect: Rect::new(x + 1.0, y + 1.0, (avail_w - 2.0).max(0.0), (block_h - 2.0).max(0.0)),
            radius: (CODE_RADIUS - 1.0).max(0.0),
            color: self.theme.code_bg,
        });
        // Trennlinie unter der Kopfzeile.
        self.ops.push(DrawOp::Rect {
            rect: Rect::new(x + 1.0, y + CODE_HEADER_H, (avail_w - 2.0).max(0.0), 1.0),
            color: self.theme.code_border,
        });

        // Sprach-Label links in der Kopfzeile (falls erkannt).
        if let Some(lang) = lang.filter(|l| !l.trim().is_empty()) {
            let label_size = (self.theme.font_size - 3.0).max(10.0);
            let label = [InlineSpan::new(
                lang.to_string(),
                TextStyle {
                    mono: true,
                    color: Some(self.theme.muted),
                    ..Default::default()
                },
            )];
            let ls = r.shape_inline(&label, label_size, None);
            let ly = y + (CODE_HEADER_H - ls.height) * 0.5;
            self.ops.push(DrawOp::Inline {
                shaped: ls,
                x: x + CODE_PAD_X,
                y: ly,
                default_color: self.theme.muted,
            });
        }

        self.ops.push(DrawOp::Inline {
            shaped,
            x: x + CODE_PAD_X,
            y: y + text_top,
            default_color: self.theme.code_text,
        });
        // Copy-Button rechts in der Kopfzeile (Fläche; gezeichnet/interagiert im Desktop).
        self.code_regions.push(CodeRegion {
            button: Rect::new(
                x + avail_w - COPY_BTN - 6.0,
                y + (CODE_HEADER_H - COPY_BTN) * 0.5,
                COPY_BTN,
                COPY_BTN,
            ),
            code: code.to_string(),
        });
        y + block_h
    }

    fn layout_quote(
        &mut self,
        blocks: &[Block],
        x: f32,
        avail_w: f32,
        y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        let inner_x = x + QUOTE_INDENT;
        let inner_w = (avail_w - QUOTE_INDENT).max(8.0);
        let end_y = self.layout_blocks(blocks, inner_x, inner_w, y, r);
        // Balken nachträglich über die ganze Höhe legen.
        self.ops.push(DrawOp::Rect {
            rect: Rect::new(x, y, QUOTE_BAR_W, (end_y - y).max(0.0)),
            color: self.theme.quote_bar,
        });
        end_y
    }

    fn layout_list(
        &mut self,
        list: &ListBlock,
        x: f32,
        avail_w: f32,
        mut y: f32,
        r: &mut dyn Renderer,
    ) -> f32 {
        let content_x = x + LIST_INDENT;
        let content_w = (avail_w - LIST_INDENT).max(8.0);
        let mut number = list.start;
        for (i, item) in list.items.iter().enumerate() {
            if i > 0 {
                y += BLOCK_GAP * 0.5;
            }
            let marker = if list.ordered {
                let m = format!("{number}.");
                number += 1;
                m
            } else {
                "•".to_string()
            };
            // Marker auf Höhe der ersten Inhaltszeile.
            let marker_spans = [InlineSpan::new(
                marker,
                TextStyle {
                    color: Some(self.theme.muted),
                    ..Default::default()
                },
            )];
            let marker_shaped = r.shape_inline(&marker_spans, self.theme.font_size, None);
            self.ops.push(DrawOp::Inline {
                shaped: marker_shaped,
                x: x + (LIST_INDENT - LIST_MARKER_W),
                y,
                default_color: self.theme.muted,
            });
            y = self.layout_blocks(&item.blocks, content_x, content_w, y, r);
        }
        y
    }

    /// Sammelt klickbare Link-Regionen aus den Span-Rechtecken eines Blocks.
    fn collect_links(&mut self, shaped: &InlineShaped, hrefs: &[Option<String>], x: f32, y: f32) {
        for sr in &shaped.span_rects {
            if let Some(Some(href)) = hrefs.get(sr.index) {
                self.links.push(LinkRegion {
                    rect: Rect::new(x + sr.rect.x, y + sr.rect.y, sr.rect.w, sr.rect.h),
                    href: href.clone(),
                });
            }
        }
    }
}

fn base_style() -> TextStyle {
    TextStyle::default()
}

fn heading_bump(level: u8) -> f32 {
    match level {
        1 => 6.0,
        2 => 3.0,
        _ => 1.0,
    }
}

/// Flacht verschachtelte Inline-Elemente zu gestylten Spans ab und merkt sich
/// je Span ein optionales Link-Ziel (für Trefferflächen).
fn flatten(
    inlines: &[Inline],
    style: TextStyle,
    theme: &MsgTheme,
    href: Option<&str>,
    spans: &mut Vec<InlineSpan>,
    hrefs: &mut Vec<Option<String>>,
) {
    for inl in inlines {
        match inl {
            Inline::Text(t) => {
                if !t.is_empty() {
                    spans.push(InlineSpan::new(t.clone(), style));
                    hrefs.push(href.map(str::to_string));
                }
            }
            Inline::SoftBreak => {
                spans.push(InlineSpan::new("\n", style));
                hrefs.push(None);
            }
            Inline::Strong(c) => {
                let mut s = style;
                s.bold = true;
                flatten(c, s, theme, href, spans, hrefs);
            }
            Inline::Emphasis(c) => {
                let mut s = style;
                s.italic = true;
                flatten(c, s, theme, href, spans, hrefs);
            }
            Inline::Strike(c) => {
                let mut s = style;
                s.strike = true;
                flatten(c, s, theme, href, spans, hrefs);
            }
            Inline::Code(t) => {
                let mut s = style;
                s.mono = true;
                s.color = Some(theme.code_text);
                s.background = Some(theme.inline_code_bg);
                spans.push(InlineSpan::new(t.clone(), s));
                hrefs.push(href.map(str::to_string));
            }
            Inline::Link { href: h, content } => {
                let mut s = style;
                s.color = Some(theme.link);
                s.underline = true;
                if content.is_empty() {
                    spans.push(InlineSpan::new(h.clone(), s));
                    hrefs.push(Some(h.clone()));
                } else {
                    flatten(content, s, theme, Some(h), spans, hrefs);
                }
            }
        }
    }
}
