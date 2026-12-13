//! A dependency-free PDF rendering of [`SiteReport`].
//!
//! Why not print the HTML from a browser? A browser adds its own headers and
//! footers (date, `127.0.0.1` URL, page title) unless the reader turns them
//! off, splits cards across pages and clips long URLs. This writer lays the
//! report out itself: A4 pages, fixed margins, the app's colours, cards kept
//! together, a page header and a "Page N of M" footer with the generation
//! time and time zone, long URLs wrapped and clickable.
//!
//! It uses the PDF standard fonts Helvetica and Helvetica-Bold (every viewer
//! has them, nothing is embedded), so text is limited to the Windows-1252
//! character set; other characters print as `?`. Crawled text (titles, URLs)
//! is untrusted: it is escaped, and only http(s) URLs become links.

use std::fmt::Write as _;

use crate::pdf_metrics::{HELVETICA, HELVETICA_BOLD};
use crate::{
    confidence_label, evidence_for, root_cause_text, scope_text, SeverityTotals, SiteReport,
    CONFIDENCE_NOTE, PRIORITY_ORDER, TOP_ACTIONS,
};
use seo_db::findings::ActionItem;

// ------------------------------------------------------------------ page

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN_X: f32 = 48.0;
/// Content starts this far below the top edge (below the page header).
const TOP: f32 = 74.0;
/// Content ends this far above the bottom edge (above the footer).
const BOTTOM: f32 = 58.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN_X;
const USABLE_H: f32 = PAGE_H - TOP - BOTTOM;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Rgb(f32, f32, f32);

const fn hex(v: u32) -> Rgb {
    Rgb(
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    )
}

/// Who the PDF is from: a name for the header and footer, an optional
/// http(s) link, and an accent colour for the brand bar and section labels.
#[derive(Debug, Clone, PartialEq)]
pub struct Brand {
    pub name: String,
    pub url: Option<String>,
    accent: Rgb,
}

impl Default for Brand {
    fn default() -> Self {
        Self {
            name: "SEO Check".into(),
            url: None,
            accent: PRIMARY,
        }
    }
}

impl Brand {
    /// `accent` is `#rrggbb`. A name is cut to 60 characters; a link that is
    /// not http(s) is dropped. Returns `None` for a malformed colour.
    pub fn new(name: &str, url: Option<&str>, accent: Option<&str>) -> Option<Self> {
        let accent = match accent {
            None => PRIMARY,
            Some(a) => {
                let h = a.strip_prefix('#').unwrap_or(a);
                if h.len() != 6 {
                    return None;
                }
                hex(u32::from_str_radix(h, 16).ok()?)
            }
        };
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        let url = url.and_then(crate::safe_link);
        Some(Self {
            name: if name.is_empty() {
                "SEO Check".into()
            } else {
                name
            },
            url,
            accent,
        })
    }

    /// The accent darkened until small text on white reads (contrast 4.5:1).
    fn text(&self) -> Rgb {
        let lum = |c: f32| {
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let mut c = self.accent;
        for _ in 0..40 {
            let l = 0.2126 * lum(c.0) + 0.7152 * lum(c.1) + 0.0722 * lum(c.2);
            if 1.05 / (l + 0.05) >= 4.5 {
                break;
            }
            c = Rgb(c.0 * 0.92, c.1 * 0.92, c.2 * 0.92);
        }
        c
    }

    /// A pale tint of the accent for panels.
    fn tint(&self) -> Rgb {
        let m = |c: f32| c * 0.12 + 0.88;
        Rgb(m(self.accent.0), m(self.accent.1), m(self.accent.2))
    }
}

// The app's palette (web/resources/css/app.css).
const FG: Rgb = hex(0x16202a);
const MUTED: Rgb = hex(0x56636f);
const PRIMARY: Rgb = hex(0x0f5f58);
const BORDER: Rgb = hex(0xd5dbe1);
const HAIRLINE: Rgb = hex(0xe4e7eb);
const PANEL: Rgb = hex(0xf4f6f8);
const WHITE: Rgb = hex(0xffffff);
const WARN_BG: Rgb = hex(0xfbf1d3);

fn severity_colors(sev: &str) -> (Rgb, Rgb) {
    match sev {
        "critical" => (hex(0x8c1c13), hex(0xfde7e4)),
        "high" => (hex(0xa4210f), hex(0xfbe9e6)),
        "medium" => (hex(0x8a5a00), hex(0xfbf1d3)),
        "low" => (hex(0x2b4a75), hex(0xe6edf7)),
        _ => (hex(0x4a5561), hex(0xeceef0)),
    }
}

// ------------------------------------------------------------------ text

#[derive(Clone, Copy, PartialEq, Debug)]
struct Style {
    bold: bool,
    size: f32,
    color: Rgb,
    /// Background of a badge (pill) drawn behind the run.
    badge: Option<Rgb>,
}

const BODY: Style = Style {
    bold: false,
    size: 9.5,
    color: FG,
    badge: None,
};

impl Style {
    fn bold(self) -> Self {
        Self { bold: true, ..self }
    }
    fn size(self, size: f32) -> Self {
        Self { size, ..self }
    }
    fn color(self, color: Rgb) -> Self {
        Self { color, ..self }
    }
}

const BADGE_PAD: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
struct Run {
    text: String,
    style: Style,
    link: Option<String>,
}

fn run(text: impl Into<String>, style: Style) -> Run {
    Run {
        text: text.into(),
        style,
        link: None,
    }
}

/// A clickable URL when it is http(s), plain text otherwise.
fn url_run(url: &str, style: Style) -> Run {
    let link = crate::safe_link(url);
    let is_web = url.starts_with("http://") || url.starts_with("https://");
    Run {
        text: if is_web && link.is_none() {
            "Private or development URL omitted".into()
        } else {
            url.to_string()
        },
        style: if link.is_some() {
            style.color(PRIMARY)
        } else {
            style
        },
        link,
    }
}

fn badge(sev: &str) -> Run {
    let (fg, bg) = severity_colors(sev);
    Run {
        text: sev.to_ascii_uppercase(),
        style: Style {
            bold: true,
            size: 7.0,
            color: fg,
            badge: Some(bg),
        },
        link: None,
    }
}

/// Windows-1252 byte for a character, `?` when it has none. Control
/// characters become spaces.
fn win_ansi(c: char) -> u8 {
    let u = c as u32;
    match u {
        0x20..=0x7e => u as u8,
        0xa0..=0xff => u as u8,
        0x09 | 0x0a | 0x0d => b' ',
        _ => match c {
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8a,
            '‹' => 0x8b,
            'Œ' => 0x8c,
            'Ž' => 0x8e,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9a,
            '›' => 0x9b,
            'œ' => 0x9c,
            'ž' => 0x9e,
            'Ÿ' => 0x9f,
            c if c.is_control() => b' ',
            _ => b'?',
        },
    }
}

fn char_width(b: u8, bold: bool) -> f32 {
    let table = if bold { &HELVETICA_BOLD } else { &HELVETICA };
    let w = if b >= 32 {
        table[usize::from(b - 32)]
    } else {
        0
    };
    // Codes without a glyph fall back to the width of a digit.
    f32::from(if w == 0 { 556 } else { w })
}

fn text_width(s: &str, style: Style) -> f32 {
    let w: f32 = s.chars().map(|c| char_width(win_ansi(c), style.bold)).sum();
    let pad = if style.badge.is_some() {
        2.0 * BADGE_PAD
    } else {
        0.0
    };
    w * style.size / 1000.0 + pad
}

/// One wrapped line: runs already cut to fit.
#[derive(Clone, Debug, Default)]
struct Line {
    runs: Vec<Run>,
}

impl Line {
    fn height(&self) -> f32 {
        let size = self
            .runs
            .iter()
            .map(|r| r.style.size)
            .fold(0.0_f32, f32::max);
        (if size == 0.0 { BODY.size } else { size }) * 1.38
    }
    fn width(&self) -> f32 {
        self.runs.iter().map(|r| text_width(&r.text, r.style)).sum()
    }
}

#[derive(Clone, Debug)]
struct Token {
    text: String,
    style: Style,
    link: Option<String>,
    /// A space follows this token (unless the line ends here).
    space: bool,
}

fn is_url_break(c: char) -> bool {
    matches!(c, '/' | '?' | '&' | '=' | '-' | '.' | '_' | '#' | ',' | ';')
}

fn tokens(runs: &[Run]) -> Vec<Token> {
    let mut out = Vec::new();
    for r in runs {
        if r.style.badge.is_some() {
            out.push(Token {
                text: r.text.clone(),
                style: r.style,
                link: None,
                space: true,
            });
            continue;
        }
        let words: Vec<&str> = r.text.split_whitespace().collect();
        let ends_with_space = r.text.ends_with(char::is_whitespace);
        for (i, w) in words.iter().enumerate() {
            let space = i + 1 < words.len() || ends_with_space;
            let urlish = r.link.is_some() || w.contains("://") || w.len() > 40;
            if urlish {
                // Break after URL punctuation so long URLs wrap.
                let mut piece = String::new();
                let mut pieces = Vec::new();
                for c in w.chars() {
                    piece.push(c);
                    if is_url_break(c) {
                        pieces.push(std::mem::take(&mut piece));
                    }
                }
                if !piece.is_empty() {
                    pieces.push(piece);
                }
                let n = pieces.len();
                for (j, p) in pieces.into_iter().enumerate() {
                    out.push(Token {
                        text: p,
                        style: r.style,
                        link: r.link.clone(),
                        space: space && j + 1 == n,
                    });
                }
            } else {
                out.push(Token {
                    text: (*w).to_string(),
                    style: r.style,
                    link: r.link.clone(),
                    space,
                });
            }
        }
    }
    out
}

/// Cuts a token that is wider than the line into pieces that fit.
fn hard_split(t: &Token, max: f32) -> Vec<Token> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in t.text.chars() {
        let mut next = cur.clone();
        next.push(c);
        if !cur.is_empty() && text_width(&next, t.style) > max {
            out.push(Token {
                text: std::mem::take(&mut cur),
                space: false,
                ..t.clone()
            });
        }
        cur.push(c);
    }
    out.push(Token {
        text: cur,
        space: t.space,
        ..t.clone()
    });
    out
}

/// Greedy line wrapping of styled runs into `max` points.
fn wrap(runs: &[Run], max: f32) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut width = 0.0_f32;
    let mut pending_space = false;
    let mut toks = Vec::new();
    for t in tokens(runs) {
        if text_width(&t.text, t.style) > max {
            toks.extend(hard_split(&t, max));
        } else {
            toks.push(t);
        }
    }
    for t in toks {
        let w = text_width(&t.text, t.style);
        let plain = Style {
            badge: None,
            ..t.style
        };
        let sw = if pending_space {
            text_width(" ", plain)
        } else {
            0.0
        };
        if !line.runs.is_empty() && width + sw + w > max {
            lines.push(std::mem::take(&mut line));
            width = 0.0;
            pending_space = false;
        }
        let gap = pending_space && !line.runs.is_empty();
        if gap {
            width += text_width(" ", plain);
        }
        width += w;
        let same =
            |last: &Run| last.style == t.style && last.link == t.link && last.style.badge.is_none();
        match line.runs.last_mut() {
            Some(last) if same(last) => {
                if gap {
                    last.text.push(' ');
                }
                last.text.push_str(&t.text);
            }
            _ => {
                if gap {
                    line.runs.push(run(" ", plain));
                }
                line.runs.push(Run {
                    text: t.text.clone(),
                    style: t.style,
                    link: t.link.clone(),
                });
            }
        }
        pending_space = t.space;
    }
    if !line.runs.is_empty() {
        lines.push(line);
    }
    lines
}

// ------------------------------------------------------------------ blocks

enum Block {
    /// Section title; kept with the start of the next block.
    Heading { kicker: String, title: String },
    /// Wrapped lines with space after; `keep` holds them on one page.
    Text {
        lines: Vec<Line>,
        after: f32,
        keep: bool,
    },
    /// A bordered box kept on one page when it fits.
    Card {
        lines: Vec<Line>,
        fill: Rgb,
        border: Rgb,
        accent: Option<Rgb>,
    },
    /// A row of key-figure tiles: (value, label, note).
    Figures(Vec<(String, String, String)>),
    /// A two-column label/value table.
    Facts(Vec<(String, Vec<Run>)>),
}

const CARD_PAD: f32 = 9.0;
const FIGURE_H: f32 = 80.0;

fn facts_lines(label: &str, value: &[Run]) -> (Vec<Line>, Vec<Line>) {
    let lw = CONTENT_W * 0.34;
    (
        wrap(&[run(label, BODY.color(MUTED))], lw - 8.0),
        wrap(value, CONTENT_W - lw - 8.0),
    )
}

fn lines_h(lines: &[Line]) -> f32 {
    lines.iter().map(Line::height).sum()
}

impl Block {
    /// Height needed to start this block on a page.
    fn min_height(&self) -> f32 {
        match self {
            Block::Heading { .. } => 40.0,
            Block::Text { lines, keep, .. } => {
                let n = if *keep { lines.len() } else { 3 };
                lines.iter().take(n).map(Line::height).sum()
            }
            Block::Card { lines, .. } => {
                let full = lines_h(lines) + 2.0 * CARD_PAD;
                if full <= USABLE_H {
                    full
                } else {
                    lines.iter().take(4).map(Line::height).sum::<f32>() + 2.0 * CARD_PAD
                }
            }
            Block::Figures(_) => FIGURE_H + 10.0,
            Block::Facts(rows) => rows
                .iter()
                .take(2)
                .map(|(l, v)| {
                    let (a, b) = facts_lines(l, v);
                    lines_h(&a).max(lines_h(&b)) + 8.0
                })
                .sum(),
        }
    }
}

// ------------------------------------------------------------------ canvas

#[derive(Default)]
struct PageBuf {
    content: String,
    /// Link rectangle, target and the Link structure element it belongs to.
    links: Vec<([f32; 4], String, usize)>,
    /// Owner (structure element index) of each marked-content id, by id.
    mcids: Vec<usize>,
}

/// A child of a structure element.
#[derive(Debug, Clone)]
enum Kid {
    /// Marked content on a page.
    Mcr { page: usize, mcid: usize },
    /// Another structure element.
    Elem(usize),
    /// A link annotation: page and index in that page's links.
    Annot { page: usize, index: usize },
}

/// One node of the PDF structure tree (tagged PDF), so screen readers and
/// reflow get headings, paragraphs, tables and links in reading order.
#[derive(Debug, Clone)]
struct Elem {
    kind: &'static str,
    parent: Option<usize>,
    kids: Vec<Kid>,
}

/// The document's structure tree, built while drawing.
#[derive(Default)]
struct Tags {
    elems: Vec<Elem>,
    /// Top-level elements, in reading order.
    roots: Vec<usize>,
}

struct Canvas {
    brand: Brand,
    tags: Tags,
    /// Open structure elements, innermost last.
    stack: Vec<usize>,
    /// Text drawn now is decoration (header, footer), not content.
    artifact: bool,
    pages: Vec<PageBuf>,
    /// Index of the page being drawn on.
    current: usize,
    /// Distance of the cursor from the top edge.
    y: f32,
}

fn num(x: f32) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

fn pdf_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('(');
    for c in s.chars() {
        let b = win_ansi(c);
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            32..=126 => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
    out.push(')');
    out
}

impl Canvas {
    fn new(brand: Brand) -> Self {
        Self {
            brand,
            tags: Tags::default(),
            stack: Vec::new(),
            artifact: false,
            pages: vec![PageBuf::default()],
            current: 0,
            y: TOP,
        }
    }

    fn page(&mut self) -> &mut PageBuf {
        &mut self.pages[self.current]
    }

    fn new_page(&mut self) {
        self.pages.push(PageBuf::default());
        self.current = self.pages.len() - 1;
        self.y = TOP;
    }

    fn remaining(&self) -> f32 {
        PAGE_H - BOTTOM - self.y
    }

    fn at_top(&self) -> bool {
        self.y <= TOP + 0.5
    }

    fn ensure(&mut self, h: f32) {
        if h > self.remaining() && !self.at_top() {
            self.new_page();
        }
    }

    /// Opens a structure element inside the current one.
    fn begin(&mut self, kind: &'static str) -> usize {
        let idx = self.tags.elems.len();
        let parent = self.stack.last().copied();
        self.tags.elems.push(Elem {
            kind,
            parent,
            kids: Vec::new(),
        });
        match parent {
            Some(p) => self.tags.elems[p].kids.push(Kid::Elem(idx)),
            None => self.tags.roots.push(idx),
        }
        self.stack.push(idx);
        idx
    }

    fn end(&mut self) {
        self.stack.pop();
    }

    /// Starts marked content owned by `elem` on the current page.
    fn mark(&mut self, elem: usize) {
        let page = self.current;
        let kind = self.tags.elems[elem].kind;
        let buf = &mut self.pages[page];
        let mcid = buf.mcids.len();
        buf.mcids.push(elem);
        let _ = writeln!(buf.content, "/{kind} <</MCID {mcid}>> BDC");
        self.tags.elems[elem].kids.push(Kid::Mcr { page, mcid });
    }

    fn rect(&mut self, x: f32, top: f32, w: f32, h: f32, fill: Option<Rgb>, stroke: Option<Rgb>) {
        let y = PAGE_H - top - h;
        let mut op = String::new();
        if let Some(Rgb(r, g, b)) = fill {
            let _ = write!(op, "{} {} {} rg ", num(r), num(g), num(b));
        }
        if let Some(Rgb(r, g, b)) = stroke {
            let _ = write!(op, "{} {} {} RG 0.75 w ", num(r), num(g), num(b));
        }
        let paint = match (fill.is_some(), stroke.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => return,
        };
        let _ = writeln!(op, "{} {} {} {} re {paint}", num(x), num(y), num(w), num(h));
        let _ = write!(self.page().content, "/Artifact BMC\n{op}EMC\n");
    }

    fn hline(&mut self, x1: f32, x2: f32, top: f32, color: Rgb, width: f32) {
        let Rgb(r, g, b) = color;
        let y = PAGE_H - top;
        let _ = writeln!(
            self.page().content,
            "/Artifact BMC {} {} {} RG {} w {} {} m {} {} l S EMC",
            num(r),
            num(g),
            num(b),
            num(width),
            num(x1),
            num(y),
            num(x2),
            num(y)
        );
    }

    /// Draws a line whose box starts `top` below the top edge.
    fn draw_line(&mut self, line: &Line, x: f32, top: f32) {
        let h = line.height();
        let base = PAGE_H - top - h * 0.76;
        let mut cx = x;
        for r in &line.runs {
            let w = text_width(&r.text, r.style);
            let mut tx = cx;
            if let Some(bg) = r.style.badge {
                let bh = r.style.size + 5.0;
                let btop = PAGE_H - base - r.style.size - 1.5;
                self.rect(cx, btop, w, bh, Some(bg), None);
                tx += BADGE_PAD;
            }
            let Rgb(cr, cg, cb) = r.style.color;
            let font = if r.style.bold { "F2" } else { "F1" };
            let visible = !r.text.trim().is_empty();
            // Links are always content; other text is content inside an open
            // element, decoration otherwise. Spacers and bullets' indents
            // carry no meaning and are decoration too.
            let link = r.link.as_ref().filter(|_| visible).map(|url| {
                let saved = std::mem::take(&mut self.stack);
                if !self.artifact {
                    self.stack = saved.clone();
                }
                let e = self.begin("Link");
                self.end();
                self.stack = saved;
                (e, url.clone())
            });
            let owner = match (&link, self.stack.last()) {
                (Some((e, _)), _) => Some(*e),
                (None, Some(top)) if !self.artifact && visible => Some(*top),
                _ => None,
            };
            match owner {
                Some(e) => self.mark(e),
                None => self.page().content.push_str("/Artifact BMC\n"),
            }
            let _ = writeln!(
                self.page().content,
                "BT /{font} {} Tf {} {} {} rg {} {} Td {} Tj ET\nEMC",
                num(r.style.size),
                num(cr),
                num(cg),
                num(cb),
                num(tx),
                num(base),
                pdf_string(&r.text)
            );
            if let Some((e, url)) = link {
                let page = self.current;
                let index = self.pages[page].links.len();
                self.pages[page].links.push((
                    [cx, base - 2.0, cx + w, base + r.style.size],
                    url,
                    e,
                ));
                self.tags.elems[e].kids.push(Kid::Annot { page, index });
            }
            cx += w;
        }
    }

    fn draw_lines(&mut self, lines: &[Line], x: f32) {
        for l in lines {
            self.draw_line(l, x, self.y);
            self.y += l.height();
        }
    }

    fn place(&mut self, block: &Block, next_min: f32) {
        match block {
            Block::Heading { kicker, title } => {
                // Gap, kicker, title and rule take about 58pt.
                self.ensure(58.0 + next_min.min(USABLE_H - 70.0));
                if !self.at_top() {
                    self.y += 14.0;
                }
                let k = wrap(
                    &[run(kicker, BODY.size(8.0).bold().color(self.brand.text()))],
                    CONTENT_W,
                );
                self.begin("H2");
                self.draw_lines(&k, MARGIN_X);
                let t = wrap(&[run(title, BODY.size(15.0).bold())], CONTENT_W);
                self.draw_lines(&t, MARGIN_X);
                self.end();
                self.y += 3.0;
                self.hline(MARGIN_X, PAGE_W - MARGIN_X, self.y, BORDER, 0.75);
                self.y += 8.0;
            }
            Block::Text { lines, after, keep } => {
                if *keep {
                    self.ensure(lines_h(lines).min(USABLE_H));
                }
                // The report title is the one line set this large.
                let big = lines
                    .iter()
                    .flat_map(|l| &l.runs)
                    .any(|r| r.style.size >= 18.0);
                let bullet = lines
                    .first()
                    .and_then(|l| l.runs.first())
                    .is_some_and(|r| r.text.starts_with('•'));
                if bullet {
                    // Bullets in a row form one list.
                    match self.tags.roots.last() {
                        Some(&l) if self.tags.elems[l].kind == "L" => self.stack.push(l),
                        _ => {
                            self.begin("L");
                        }
                    }
                    self.begin("LI");
                    self.begin("LBody");
                } else {
                    self.begin(if big { "H1" } else { "P" });
                }
                for l in lines {
                    self.ensure(l.height());
                    self.draw_line(l, MARGIN_X, self.y);
                    self.y += l.height();
                }
                self.end();
                if bullet {
                    self.end();
                    self.end();
                }
                self.y += after;
            }
            Block::Card {
                lines,
                fill,
                border,
                accent,
            } => {
                let inner_x = MARGIN_X + CARD_PAD + if accent.is_some() { 3.0 } else { 0.0 };
                let full = lines_h(lines) + 2.0 * CARD_PAD;
                self.ensure(full.min(USABLE_H));
                let mut rest: &[Line] = lines;
                while !rest.is_empty() {
                    // Lines that fit on this page.
                    let room = self.remaining() - 2.0 * CARD_PAD;
                    let mut used = 0.0;
                    let mut n = 0;
                    for l in rest {
                        if used + l.height() > room && n > 0 {
                            break;
                        }
                        used += l.height();
                        n += 1;
                    }
                    let h = used + 2.0 * CARD_PAD;
                    self.rect(MARGIN_X, self.y, CONTENT_W, h, Some(*fill), Some(*border));
                    if let Some(a) = accent {
                        self.rect(MARGIN_X, self.y, 3.0, h, Some(*a), None);
                    }
                    let top = self.y;
                    self.y += CARD_PAD;
                    if self.stack.is_empty() {
                        self.begin("Sect");
                    }
                    for l in &rest[..n] {
                        self.begin("P");
                        self.draw_line(l, inner_x, self.y);
                        self.end();
                        self.y += l.height();
                    }
                    self.y = top + h;
                    rest = &rest[n..];
                    if !rest.is_empty() {
                        self.new_page();
                    }
                }
                self.end();
                self.y += 8.0;
            }
            Block::Figures(items) => {
                self.ensure(FIGURE_H + 10.0);
                let n = items.len().max(1) as f32;
                let gap = 8.0;
                let w = (CONTENT_W - gap * (n - 1.0)) / n;
                self.begin("Sect");
                for (i, (value, label, note)) in items.iter().enumerate() {
                    self.begin("P");
                    let x = MARGIN_X + i as f32 * (w + gap);
                    self.rect(x, self.y, w, FIGURE_H, Some(WHITE), Some(BORDER));
                    self.rect(x, self.y, w, 2.5, Some(self.brand.accent), None);
                    let label_style = BODY.size(8.0).bold().color(MUTED);
                    let mut top = self.y + 8.0;
                    for (k, l) in wrap(&[run(label, label_style)], w - 14.0)
                        .iter()
                        .take(2)
                        .enumerate()
                    {
                        self.draw_line(l, x + 7.0, top + k as f32 * l.height());
                    }
                    // Labels get two lines, so the values line up.
                    top += 2.0 * label_style.size * 1.38;
                    if let Some(l) = wrap(&[run(value, BODY.size(17.0).bold())], w - 14.0).first() {
                        self.draw_line(l, x + 7.0, top);
                        top += l.height();
                    }
                    for l in wrap(&[run(note, BODY.size(8.0).color(MUTED))], w - 14.0)
                        .iter()
                        .take(2)
                    {
                        if top + l.height() > self.y + FIGURE_H - 2.0 {
                            break;
                        }
                        self.draw_line(l, x + 7.0, top);
                        top += l.height();
                    }
                    self.end();
                }
                self.end();
                self.y += FIGURE_H + 10.0;
            }
            Block::Facts(rows) => {
                let lw = CONTENT_W * 0.34;
                self.begin("Table");
                for (label, value) in rows {
                    let (a, b) = facts_lines(label, value);
                    let h = lines_h(&a).max(lines_h(&b)) + 8.0;
                    self.ensure(h);
                    self.begin("TR");
                    let top = self.y + 4.0;
                    let mut t = top;
                    self.begin("TH");
                    for l in &a {
                        self.draw_line(l, MARGIN_X, t);
                        t += l.height();
                    }
                    self.end();
                    t = top;
                    self.begin("TD");
                    for l in &b {
                        self.draw_line(l, MARGIN_X + lw, t);
                        t += l.height();
                    }
                    self.end();
                    self.end();
                    self.y += h;
                    self.hline(MARGIN_X, PAGE_W - MARGIN_X, self.y, HAIRLINE, 0.5);
                }
                self.end();
                self.y += 8.0;
            }
        }
    }

    fn header_footer(&mut self, domain: &str, generated: &str) {
        let total = self.pages.len();
        self.stack.clear();
        self.artifact = true;
        for i in 0..total {
            self.current = i;
            self.rect(0.0, 0.0, PAGE_W, 5.0, Some(self.brand.accent), None);
            let brand = wrap(
                &[run(
                    self.brand.name.clone(),
                    BODY.size(10.0).bold().color(self.brand.text()),
                )],
                CONTENT_W * 0.33,
            )
            .into_iter()
            .next()
            .unwrap_or_default();
            self.draw_line(&brand, MARGIN_X, 22.0);
            let right = wrap(
                &[run(
                    format!("Technical SEO report · {domain}"),
                    BODY.size(8.5).color(MUTED),
                )],
                CONTENT_W * 0.65,
            )
            .into_iter()
            .next()
            .unwrap_or_default();
            let rx = PAGE_W - MARGIN_X - right.width();
            self.draw_line(&right, rx, 24.0);
            self.hline(MARGIN_X, PAGE_W - MARGIN_X, 44.0, HAIRLINE, 0.75);

            let fy = PAGE_H - BOTTOM + 22.0;
            self.hline(MARGIN_X, PAGE_W - MARGIN_X, fy - 6.0, HAIRLINE, 0.75);
            let mut runs = vec![run(
                format!("Generated {generated}"),
                BODY.size(8.0).color(MUTED),
            )];
            if let Some(u) = self.brand.url.clone() {
                runs.push(run(
                    "\u{a0}\u{a0}·\u{a0}\u{a0}",
                    BODY.size(8.0).color(MUTED),
                ));
                runs.push(url_run(&u, BODY.size(8.0)));
            }
            let left = wrap(&runs, CONTENT_W * 0.75)
                .into_iter()
                .next()
                .unwrap_or_default();
            self.draw_line(&left, MARGIN_X, fy);
            let pn = Line {
                runs: vec![run(
                    format!("Page {} of {total}", i + 1),
                    BODY.size(8.0).bold().color(MUTED),
                )],
            };
            let px = PAGE_W - MARGIN_X - pn.width();
            self.draw_line(&pn, px, fy);
        }
        self.artifact = false;
        self.current = total.saturating_sub(1);
    }
}

fn layout(blocks: &[Block], domain: &str, generated: &str, brand: &Brand) -> (Vec<PageBuf>, Tags) {
    let mut c = Canvas::new(brand.clone());
    for (i, b) in blocks.iter().enumerate() {
        // What must follow on the same page: the next block, and for a
        // heading also any short notes under it plus the first real block,
        // so a heading never ends a page alone with its intro.
        let mut next = 0.0;
        for nb in blocks.iter().skip(i + 1).take(3) {
            next += nb.min_height();
            if !matches!(b, Block::Heading { .. }) || !matches!(nb, Block::Text { .. }) {
                break;
            }
        }
        c.place(b, next);
    }
    c.header_footer(domain, generated);
    (c.pages, c.tags)
}

// ------------------------------------------------------------------ file

fn uri_escape(url: &str) -> String {
    let mut out = String::new();
    for b in url.bytes() {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x21..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn ascii(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() {
                c
            } else {
                '?'
            }
        })
        .collect()
}

fn write_pdf(pages: &[PageBuf], tags: &Tags, title: &str, created: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut offsets: Vec<usize> = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");
    // Object numbers: 1 catalog, 2 pages, 3 F1, 4 F2, 5 info, then per page
    // (page, content), then the structure tree root, its parent tree, the
    // Document element, every structure element, and last every link
    // annotation.
    let n = pages.len();
    let page_obj = |i: usize| 6 + 2 * i;
    let tree_root = 6 + 2 * n;
    let parent_tree = tree_root + 1;
    let doc = tree_root + 2;
    let elem_obj = |i: usize| doc + 1 + i;
    let annot_base = doc + 1 + tags.elems.len();
    let mut first_annot = Vec::with_capacity(n);
    let mut total_annots = 0;
    for p in pages {
        first_annot.push(total_annots);
        total_annots += p.links.len();
    }
    let annot_obj = |page: usize, index: usize| annot_base + first_annot[page] + index;

    let mut obj = |out: &mut Vec<u8>, body: String| {
        offsets.push(out.len());
        let k = offsets.len();
        out.extend_from_slice(format!("{k} 0 obj\n").as_bytes());
        out.extend_from_slice(body.as_bytes());
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(
        &mut out,
        format!(
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot {tree_root} 0 R /MarkInfo << /Marked true >> \
             /Lang (en) /ViewerPreferences << /DisplayDocTitle true >> >>"
        ),
    );
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", page_obj(i))).collect();
    obj(
        &mut out,
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
    );
    obj(
        &mut out,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    );
    obj(
        &mut out,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .into(),
    );
    obj(
        &mut out,
        format!(
            "<< /Title {} /Producer (SEO Intelligence report renderer) /CreationDate (D:{}Z) >>",
            pdf_string(&ascii(title)),
            created
        ),
    );
    for (i, p) in pages.iter().enumerate() {
        let annots: Vec<String> = (0..p.links.len())
            .map(|k| format!("{} 0 R", annot_obj(i, k)))
            .collect();
        obj(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> \
                 /Contents {} 0 R /StructParents {i} /Tabs /S{} >>",
                num(PAGE_W),
                num(PAGE_H),
                page_obj(i) + 1,
                if annots.is_empty() {
                    String::new()
                } else {
                    format!(" /Annots [{}]", annots.join(" "))
                }
            ),
        );
        obj(
            &mut out,
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                p.content.len(),
                p.content
            ),
        );
    }
    // Parent tree: per page, the element owning each marked-content id;
    // then, per link annotation, its Link element.
    let mut nums = String::new();
    for (i, p) in pages.iter().enumerate() {
        let owners: Vec<String> = p
            .mcids
            .iter()
            .map(|e| format!("{} 0 R", elem_obj(*e)))
            .collect();
        let _ = write!(nums, "{i} [{}] ", owners.join(" "));
    }
    for (i, p) in pages.iter().enumerate() {
        for (k, (_, _, e)) in p.links.iter().enumerate() {
            let _ = write!(nums, "{} {} 0 R ", n + first_annot[i] + k, elem_obj(*e));
        }
    }
    obj(
        &mut out,
        format!(
            "<< /Type /StructTreeRoot /K {doc} 0 R /ParentTree {parent_tree} 0 R /ParentTreeNextKey {} >>",
            n + total_annots
        ),
    );
    obj(&mut out, format!("<< /Nums [{}] >>", nums.trim_end()));
    let roots: Vec<String> = tags
        .roots
        .iter()
        .map(|e| format!("{} 0 R", elem_obj(*e)))
        .collect();
    obj(
        &mut out,
        format!(
            "<< /Type /StructElem /S /Document /P {tree_root} 0 R /K [{}] >>",
            roots.join(" ")
        ),
    );
    for e in &tags.elems {
        let kids: Vec<String> = e
            .kids
            .iter()
            .map(|k| match k {
                Kid::Mcr { page, mcid } => {
                    format!("<< /Type /MCR /Pg {} 0 R /MCID {mcid} >>", page_obj(*page))
                }
                Kid::Elem(c) => format!("{} 0 R", elem_obj(*c)),
                Kid::Annot { page, index } => format!(
                    "<< /Type /OBJR /Obj {} 0 R /Pg {} 0 R >>",
                    annot_obj(*page, *index),
                    page_obj(*page)
                ),
            })
            .collect();
        let parent = e.parent.map_or(doc, elem_obj);
        let attrs = if e.kind == "TH" {
            " /A << /O /Table /Scope /Row >>"
        } else {
            ""
        };
        obj(
            &mut out,
            format!(
                "<< /Type /StructElem /S /{} /P {parent} 0 R{attrs} /K [{}] >>",
                e.kind,
                kids.join(" ")
            ),
        );
    }
    for (i, p) in pages.iter().enumerate() {
        for (k, (r, url, _)) in p.links.iter().enumerate() {
            obj(
                &mut out,
                format!(
                    "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] /StructParent {} \
                     /Contents {} /A << /S /URI /URI ({}) >> >>",
                    num(r[0]),
                    num(r[1]),
                    num(r[2]),
                    num(r[3]),
                    n + first_annot[i] + k,
                    pdf_string(&ascii(&format!("Link to {url}"))),
                    uri_escape(url)
                ),
            );
        }
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for o in &offsets {
        let _ = writeln!(tail, "{o:010} 00000 n ");
    }
    let _ = write!(
        tail,
        "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len() + 1
    );
    out.extend_from_slice(tail.as_bytes());
    out
}

// ------------------------------------------------------------------ report

fn para(runs: Vec<Run>) -> Block {
    Block::Text {
        lines: wrap(&runs, CONTENT_W),
        after: 6.0,
        keep: false,
    }
}

fn plain(text: &str) -> Block {
    para(vec![run(text, BODY)])
}

fn note(text: &str) -> Block {
    para(vec![run(text, BODY.size(8.5).color(MUTED))])
}

/// One block per item, each kept on one page.
fn bullets(items: &[String], style: Style) -> Vec<Block> {
    items
        .iter()
        .map(|it| {
            let mut lines = Vec::new();
            let wrapped = wrap(&[run(it.as_str(), style)], CONTENT_W - 12.0);
            for (i, l) in wrapped.into_iter().enumerate() {
                let mut runs = vec![run(if i == 0 { "•  " } else { "    " }, style)];
                runs.extend(l.runs);
                lines.push(Line { runs });
            }
            Block::Text {
                lines,
                after: 3.0,
                keep: true,
            }
        })
        .collect()
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn sev_text(t: &SeverityTotals) -> String {
    format!(
        "{} critical, {} high, {} medium, {} low, {} info",
        t.critical, t.high, t.medium, t.low, t.info
    )
}

fn card_inner() -> f32 {
    CONTENT_W - 2.0 * CARD_PAD - 3.0
}

fn labelled(label: &str, text: &str, style: Style) -> Vec<Line> {
    wrap(
        &[run(format!("{label} "), style.bold()), run(text, style)],
        card_inner(),
    )
}

/// Smallest text in the document: detail lines, URLs and evidence. Kept at
/// 8.5 pt so it stays readable printed and zoomed out.
const DETAIL: Style = Style { size: 8.5, ..BODY };

/// "What was seen" lines under an example URL, indented.
fn evidence(lines: &[String], max: usize, inner: f32) -> Vec<Line> {
    let mut out = Vec::new();
    for l in lines.iter().take(max) {
        for (k, w) in wrap(&[run(l.as_str(), DETAIL.color(MUTED))], inner - 12.0)
            .into_iter()
            .enumerate()
        {
            let mut runs = vec![run(
                if k == 0 { "–  " } else { "    " },
                DETAIL.color(MUTED),
            )];
            runs.extend(w.runs);
            out.push(Line { runs });
        }
    }
    out
}

fn action_card(n: usize, i: &ActionItem, examples: usize, evidence_lines: usize) -> Block {
    let inner = card_inner();
    let mut lines = wrap(
        &[
            run(format!("{n}. {} ", i.title), BODY.size(11.0).bold()),
            badge(&i.severity),
        ],
        inner,
    );
    lines.extend(wrap(
        &[run(
            format!(
                "{} · confidence: {} · {} · {} · effort {}",
                i.priority_label,
                confidence_label(i.confidence),
                scope_text(i),
                i.classification.replace('_', " "),
                i.effort
            ),
            BODY.size(8.5).color(MUTED),
        )],
        inner,
    ));
    lines.push(Line {
        runs: vec![run("", BODY.size(3.0))],
    });
    lines.extend(labelled("What to do:", &i.recommendation, BODY));
    if !i.shared_resources.is_empty() {
        let shared = i
            .shared_resources
            .iter()
            .take(3)
            .map(|r| format!("{} (at least {} pages)", r.url, r.pages))
            .collect::<Vec<_>>()
            .join("; ");
        lines.extend(labelled("Shared images to check:", &shared, BODY.size(8.5)));
        lines.extend(wrap(
            &[run(
                "External CSS was not checked; repeated use does not by itself prove layout shift.",
                DETAIL.color(MUTED),
            )],
            inner,
        ));
    }
    lines.extend(labelled(
        "Why it matters:",
        &i.impact,
        BODY.size(8.5).color(MUTED),
    ));
    if let Some(t) = root_cause_text(i) {
        lines.extend(labelled("Shared root cause:", &t, BODY.size(8.5)));
    }
    lines.extend(labelled(
        "Why this position:",
        &i.priority_reason,
        BODY.size(8.5).color(MUTED),
    ));
    if examples > 0 && !i.example_urls.is_empty() {
        let shown = i.example_urls.len().min(examples);
        let total = i.affected.max(i.example_urls.len() as i64);
        lines.push(Line {
            runs: vec![run(
                if total as usize > shown {
                    format!("Examples ({shown} of {total}):")
                } else {
                    "Affected:".to_string()
                },
                BODY.size(8.5).bold(),
            )],
        });
        for u in i.example_urls.iter().take(shown) {
            lines.extend(wrap(&[url_run(u, DETAIL)], inner));
            lines.extend(evidence(&evidence_for(i, u), evidence_lines, inner));
        }
    }
    let (fg, _) = severity_colors(&i.severity);
    Block::Card {
        lines,
        fill: WHITE,
        border: BORDER,
        accent: Some(fg),
    }
}

/// Vertical space inside a card, as an empty line of the given height.
fn gap(height: f32) -> Line {
    Line {
        runs: vec![run("", BODY.size(height / 1.38))],
    }
}

/// Text and fill colours of a Technical SEO Health band. The band is always
/// written out as well, never shown by colour alone.
fn band_colors(band: Option<crate::health::Band>) -> (Rgb, Rgb) {
    use crate::health::Band;
    match band {
        Some(Band::StrongFoundation) => (hex(0x0d5c3f), hex(0xe2f2ea)),
        Some(Band::NeedsImprovement) => (hex(0x8a5a00), hex(0xfbf1d3)),
        Some(Band::NeedsAttention) => (hex(0xa4210f), hex(0xfbe9e6)),
        None => (hex(0x4a5561), hex(0xeceef0)),
    }
}

/// The Technical SEO Health card: score, band, pages and crawl status with
/// its limitation, the main factors and a one-line method.
fn health_blocks(h: &crate::health::Health) -> Vec<Block> {
    let (fg, bg) = band_colors(h.band);
    let inner = card_inner();
    let mut lines = wrap(
        &[run(
            "TECHNICAL SEO HEALTH",
            BODY.size(8.0).bold().color(MUTED),
        )],
        inner,
    );
    let mut head = Vec::new();
    match h.score {
        Some(score) => {
            head.push(run(format!("{score}"), BODY.size(26.0).bold().color(fg)));
            head.push(run("/100   ", BODY.size(12.0).bold().color(MUTED)));
        }
        None => head.push(run("No score   ", BODY.size(18.0).bold().color(fg))),
    }
    head.push(Run {
        text: h.label.to_ascii_uppercase(),
        style: Style {
            bold: true,
            size: 8.0,
            color: fg,
            badge: Some(bg),
        },
        link: None,
    });
    lines.extend(wrap(&head, inner));
    lines.push(gap(4.0));
    lines.extend(wrap(
        &[run(
            format!(
                "{} checked  ·  {}",
                plural(h.pages_checked, "page", "pages"),
                h.crawl_status_label
            ),
            BODY.size(10.0).bold(),
        )],
        inner,
    ));
    lines.extend(wrap(
        &[run(h.crawl_note.as_str(), DETAIL.color(MUTED))],
        inner,
    ));
    if !h.factors.is_empty() {
        lines.push(gap(8.0));
        lines.extend(wrap(
            &[run("Main factors that lowered the score", BODY.bold())],
            inner,
        ));
        for (n, f) in h.factors.iter().take(3).enumerate() {
            lines.extend(wrap(
                &[
                    run(format!("{}. {} ", n + 1, f.title), BODY),
                    run(
                        format!(
                            "– {}, {:.1} points, {} in this check",
                            f.area_label,
                            f.points,
                            plural(f.observed, "finding", "findings")
                        ),
                        DETAIL.color(MUTED),
                    ),
                ],
                inner,
            ));
        }
    }
    if let Some(c) = &h.ceiling {
        lines.push(gap(4.0));
        lines.extend(wrap(
            &[
                run(format!("Capped at {}: ", c.max), DETAIL.bold()),
                run(c.reason.as_str(), DETAIL),
            ],
            inner,
        ));
    }
    if h.not_rechecked > 0 {
        lines.extend(wrap(
            &[run(
                format!(
                    "{} older findings could not be rechecked; they are listed separately and not counted.",
                    h.not_rechecked
                ),
                DETAIL.color(MUTED),
            )],
            inner,
        ));
    }
    lines.push(gap(8.0));
    lines.extend(wrap(
        &[
            run("How it works: ", DETAIL.bold().color(MUTED)),
            run(
                "100 points split by area (availability and indexing 45, internal links 25, content 15, \
                 performance 10, other checks 5). Confirmed problems count fully, likely problems half, and \
                 a problem caused by another counts a quarter. Details under About this check.",
                DETAIL.color(MUTED),
            ),
        ],
        inner,
    ));
    lines.extend(wrap(
        &[run(h.disclaimer.as_str(), DETAIL.color(MUTED))],
        inner,
    ));
    vec![Block::Card {
        lines,
        fill: WHITE,
        border: BORDER,
        accent: Some(fg),
    }]
}

/// Next numbered section kicker, e.g. "02 / PRIORITIES". Sections that are
/// left out leave no gap.
fn kicker(sec: &mut u32, name: &str) -> String {
    *sec += 1;
    format!("{:02} / {name}", *sec)
}

fn build(r: &SiteReport, brand: &Brand) -> Vec<Block> {
    let z = &r.timezone;
    let mut b = Vec::new();
    let mut sec = 0;
    let s = &r.summary;

    // Title
    b.push(Block::Text {
        lines: wrap(
            &[run(
                "TECHNICAL SEO REPORT",
                BODY.size(8.5).bold().color(brand.text()),
            )],
            CONTENT_W,
        ),
        after: 2.0,
        keep: false,
    });
    b.push(Block::Text {
        lines: wrap(&[run(&r.website.name, BODY.size(22.0).bold())], CONTENT_W),
        after: 0.0,
        keep: false,
    });
    b.push(Block::Text {
        lines: wrap(
            &[run(&r.website.primary_domain, BODY.size(10.5).color(MUTED))],
            CONTENT_W,
        ),
        after: 10.0,
        keep: false,
    });

    let mut facts: Vec<(String, Vec<Run>)> = Vec::new();
    if let Some(c) = &r.basis.crawl {
        facts.push(("Start URL".into(), vec![url_run(&c.start_url, BODY)]));
        if let Some(f) = c.finished_at {
            facts.push(("Crawl finished".into(), vec![run(z.format(f), BODY)]));
        }
        if let Some(d) = c.duration_seconds {
            facts.push(("Crawl duration".into(), vec![run(format!("{d} s"), BODY)]));
        }
        facts.push((
            "Scope".into(),
            vec![run(
                if r.basis.complete {
                    format!(
                        "The crawl finished without an early stop ({} URLs discovered); see coverage for skipped URLs.",
                        c.pages_discovered
                    )
                } else {
                    format!(
                        "Partial crawl, stopped early ({}). {} discovered, {} requested.",
                        c.stop_reason
                            .as_deref()
                            .unwrap_or("unknown reason")
                            .replace('_', " "),
                        c.pages_discovered,
                        c.pages_crawled + c.pages_failed
                    )
                },
                BODY,
            )],
        ));
    }
    facts.push(("Method".into(), vec![run(r.method_summary(), BODY)]));
    facts.push((
        "Report generated".into(),
        vec![run(z.format(r.generated_at), BODY)],
    ));
    b.push(Block::Facts(facts));

    // Summary
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "SUMMARY"),
        title: "Where the website stands".into(),
    });
    b.extend(health_blocks(&r.health));
    let mut summary_text = s.headline.clone();
    if !r.basis.complete {
        summary_text
            .push_str(" This crawl was partial, so unchecked pages may contain additional issues.");
    }
    if r.search.is_none() {
        summary_text.push_str(
            " Google Search Console data was not available; this is not a whole-site assessment.",
        );
    }
    b.push(Block::Card {
        lines: wrap(&[run(&summary_text, BODY.size(10.5))], card_inner()),
        fill: brand.tint(),
        border: brand.tint(),
        accent: Some(brand.accent),
    });
    if r.basis.crawl.is_some() {
        b.push(Block::Figures(vec![
            (
                s.pages_checked.to_string(),
                "PAGES CHECKED".into(),
                "URLs that answered in this crawl".into(),
            ),
            (
                s.pages_with_serious_issues.to_string(),
                "PAGES WITH SERIOUS ISSUES".into(),
                "critical or high finding in the latest crawl".into(),
            ),
            (
                s.pages_with_any_issue.to_string(),
                "PAGES WITH ANY ISSUE".into(),
                "observed in the latest crawl".into(),
            ),
            (
                s.open_findings.total().to_string(),
                "OPEN FINDINGS".into(),
                format!(
                    "occurrences across {}",
                    plural(s.issue_groups as i64, "kind of issue", "kinds of issue")
                ),
            ),
        ]));
        let current: i64 = r.all_issue_groups.iter().map(|i| i.observed_latest).sum();
        let carried: i64 = r.all_issue_groups.iter().map(|i| i.not_rechecked).sum();
        b.push(note(&format!("Open occurrences: {current} observed in the latest crawl; {carried} were last observed earlier and could not be rechecked. The latter are not confirmed current or fixed.")));
        b.push(note(&format!(
            "Open findings by severity: {}. A page can have several findings, so findings and pages are counted \
             separately and never added together.",
            sev_text(&s.open_findings)
        )));
        if s.baseline {
            b.push(note(
                "This first analysed crawl is the baseline. Later crawls can show changes for pages that are rechecked.",
            ));
        }
    }
    if !r.basis.complete && r.basis.crawl.is_some() {
        let text = match &r.insights.rerun {
            Some(rerun) => rerun.text.clone(),
            None => "This was a partial crawl. Some pages were not checked, so some issues may be missing and \
                     site-wide findings were not marked fixed. See Coverage and limitations."
                .to_string(),
        };
        let mut lines = wrap(&[run("Partial crawl", BODY.bold())], card_inner());
        lines.extend(wrap(&[run(text, BODY)], card_inner()));
        b.push(Block::Card {
            lines,
            fill: WARN_BG,
            border: WARN_BG,
            accent: Some(severity_colors("medium").0),
        });
    }
    for c in &r.insights.caveats {
        let mut lines = wrap(
            &[run(format!("Read with care: {}", c.title), BODY.bold())],
            card_inner(),
        );
        lines.extend(wrap(&[run(c.text.as_str(), BODY)], card_inner()));
        b.push(Block::Card {
            lines,
            fill: PANEL,
            border: BORDER,
            accent: None,
        });
    }

    // Priorities
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "PRIORITIES"),
        title: "Fix these first".into(),
    });
    if r.basis.crawl.is_none() {
        b.push(plain(
            "No crawl has been analysed yet, so there is nothing to prioritise.",
        ));
    } else if r.all_issue_groups.is_empty() {
        b.push(plain(
            "No open issues were found in the latest analysed crawl.",
        ));
    } else {
        b.push(note(PRIORITY_ORDER));
        b.push(note(CONFIDENCE_NOTE));
        if let Some(u) = &r.details_url {
            b.push(para(vec![
                run("Every affected URL, with full evidence: ", DETAIL.bold()),
                url_run(u, DETAIL),
            ]));
        }
        let shown = r.all_issue_groups.len().min(TOP_ACTIONS);
        for (n, i) in r.all_issue_groups.iter().take(shown).enumerate() {
            b.push(action_card(n + 1, i, 0, 0));
        }
        if r.all_issue_groups.len() > shown {
            b.push(note(&format!(
                "Showing the top {shown} of {} kinds of issue. The appendix lists each kind with examples and available evidence.",
                r.all_issue_groups.len()
            )));
        }
    }

    if !r.insights.fixes.is_empty() || r.insights.tool_speed.is_some() {
        b.push(Block::Heading {
            kicker: kicker(&mut sec, "PRACTICAL FIXES"),
            title: "Speed and crawling, biggest first".into(),
        });
        if !r.insights.fixes.is_empty() {
            b.push(note(
                "Worked out from this check's measurements. The kinds of issue they relate to are listed under Priorities and in the appendix.",
            ));
        }
        for (n, f) in r.insights.fixes.iter().enumerate() {
            let mut lines = wrap(
                &[run(
                    format!("{}. {}", n + 1, f.title),
                    BODY.size(10.5).bold(),
                )],
                card_inner(),
            );
            lines.extend(wrap(&[run(f.text.as_str(), BODY)], card_inner()));
            b.push(Block::Card {
                lines,
                fill: WHITE,
                border: BORDER,
                accent: Some(brand.accent),
            });
        }
        if let Some(t) = &r.insights.tool_speed {
            b.push(para(vec![
                run("This check's own speed: ", DETAIL.bold().color(MUTED)),
                run(t.as_str(), DETAIL.color(MUTED)),
            ]));
        }
    }

    if !r.tool_configuration.is_empty() {
        b.push(Block::Heading {
            kicker: kicker(&mut sec, "CRAWL SETTINGS"),
            title: "Settings to change for the next crawl".into(),
        });
        b.push(note(
            "These are settings of this tool, not fixes to the website.",
        ));
        b.extend(bullets(&r.tool_configuration, BODY));
    }

    // Changes
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "CHANGES"),
        title: "Changes since the previous crawl".into(),
    });
    if r.basis.crawl.is_none() {
        b.push(plain("No crawl has been analysed yet."));
    } else if s.baseline {
        b.push(plain(
            "There is no earlier crawl to compare with. This crawl is the baseline.",
        ));
    } else {
        let c = &s.changes_since_previous_crawl;
        b.push(plain(&format!(
            "{} new · {} fixed (no longer seen when rechecked) · {} came back.",
            c.opened, c.resolved, c.regressed
        )));
        b.push(note(&crate::changes_note(
            c,
            r.changes.len().min(25),
            r.details_url.is_some(),
        )));
        let rows: Vec<(String, Vec<Run>)> = r
            .changes
            .iter()
            .take(25)
            .map(|ch| {
                let label = match ch.kind.as_str() {
                    "opened" => "New",
                    "resolved" => "No longer seen",
                    "regressed" => "Came back",
                    k => k,
                };
                let mut v = vec![badge(&ch.severity), run(format!("{} ", ch.title), BODY)];
                if let Some(u) = &ch.url {
                    v.push(url_run(u, BODY.size(8.5)));
                }
                (label.to_string(), v)
            })
            .collect();
        if !rows.is_empty() {
            b.push(Block::Facts(rows));
        }
        if let Some(u) = &r.details_url {
            b.push(para(vec![
                run("All changes online: ", DETAIL.bold()),
                url_run(u, DETAIL),
            ]));
        }
    }

    // Coverage
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "COVERAGE"),
        title: "What the crawler did".into(),
    });
    if let Some(a) = &r.basis.crawl_activity {
        b.push(Block::Facts(
            a.rows()
                .into_iter()
                .map(|(l, v)| (l.to_string(), vec![run(v, BODY)]))
                .collect(),
        ));
    } else {
        b.push(plain("No crawl has been analysed yet."));
    }
    if let Some(cov) = &r.coverage {
        if !cov.status_classes.is_empty() {
            let rows = cov
                .status_classes
                .iter()
                .map(|x| {
                    (
                        if x.key == "failed" {
                            "No HTTP answer".to_string()
                        } else {
                            format!("HTTP {}", x.key)
                        },
                        vec![run(x.count.to_string(), BODY)],
                    )
                })
                .collect();
            b.push(Block::Text {
                lines: wrap(&[run("Answers by status", BODY.bold())], CONTENT_W),
                after: 2.0,
                keep: false,
            });
            b.push(Block::Facts(rows));
        }
        let k = &cov.counts;
        b.push(note(&crate::coverage_text(k)));
        let t = &cov.timing;
        if t.samples > 0 {
            let ms = |v: Option<f64>| {
                v.map(|v| format!("{v:.0} ms"))
                    .unwrap_or_else(|| "not measured".into())
            };
            b.push(note(&format!(
                "Server response time measured by the crawler over {} pages: median {}, 90th percentile {}, \
                 slowest {}. This is the time to receive the HTML, not Core Web Vitals or real-user data.",
                t.samples,
                ms(t.p50_ms),
                ms(t.p90_ms),
                t.max_ms
                    .map(|v| format!("{v} ms"))
                    .unwrap_or_else(|| "not measured".into()),
            )));
        } else {
            b.push(note("Server response time: not measured in this crawl."));
        }
    }

    // Search Console
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "GOOGLE DATA"),
        title: "Google Search Console".into(),
    });
    match &r.search {
        None => b.push(plain(
            "Search Console is not connected, so this report has no Google data: it does not say whether \
             pages are indexed or how they rank.",
        )),
        Some(sr) => {
            b.push(note(&format!(
                "Observed data from {} for {}, {} to {}, compared with {} to {}.",
                sr.source,
                sr.site_url,
                sr.period_start,
                sr.period_end,
                sr.previous_start,
                sr.previous_end
            )));
            let fmt = |t: &crate::SearchTotals| {
                format!(
                    "{} clicks · {} impressions · CTR {} · average position {}",
                    t.clicks,
                    t.impressions,
                    t.ctr
                        .map(|c| format!("{:.2}%", c * 100.0))
                        .unwrap_or_else(|| "not available".into()),
                    t.position
                        .map(|p| format!("{p:.1}"))
                        .unwrap_or_else(|| "not available".into())
                )
            };
            b.push(Block::Facts(vec![
                ("This period".into(), vec![run(fmt(&sr.current), BODY)]),
                ("Previous period".into(), vec![run(fmt(&sr.previous), BODY)]),
            ]));
        }
    }

    // Limitations
    b.push(Block::Heading {
        kicker: kicker(&mut sec, "ABOUT THIS CHECK"),
        title: "Coverage and limitations".into(),
    });
    let statement = r.statement_in_zone();
    b.push(plain(&statement));
    if !r.basis.limitations.is_empty() {
        b.extend(bullets(&r.basis.limitations, BODY.size(9.0)));
    }
    b.push(Block::Text {
        lines: wrap(
            &[run(
                "How the Technical SEO Health score works",
                BODY.size(11.0).bold(),
            )],
            CONTENT_W,
        ),
        after: 4.0,
        keep: false,
    });
    b.extend(bullets(&r.health.method, BODY.size(9.0)));
    if !r.health.limitations.is_empty() {
        b.push(Block::Text {
            lines: wrap(&[run("What this score cannot see", BODY.bold())], CONTENT_W),
            after: 3.0,
            keep: false,
        });
        b.extend(bullets(&r.health.limitations, BODY.size(9.0)));
    }
    b.push(note(&r.health.disclaimer));

    // Appendix
    if !r.all_issue_groups.is_empty() {
        b.push(Block::Heading {
            kicker: "APPENDIX".into(),
            title: format!(
                "All {} open kinds of issue, with evidence",
                r.all_issue_groups.len()
            ),
        });
        b.push(note(
            "In priority order. Up to five example URLs each, with what the crawler saw at each one (the answer \
             it got, the tag or header it read, where the link was found). Download the complete stored findings as CSV in the local app, or request an authorized export from your report provider. Evidence is limited to what the crawl collected.",
        ));
        if let Some(u) = &r.details_url {
            b.push(para(vec![
                run("Full findings online: ", DETAIL.bold()),
                url_run(u, DETAIL),
            ]));
        }
        for (n, i) in r.all_issue_groups.iter().enumerate() {
            let inner = card_inner();
            let mut lines = wrap(
                &[
                    run(format!("{}. {} ", n + 1, i.title), BODY.bold()),
                    badge(&i.severity),
                ],
                inner,
            );
            lines.extend(wrap(
                &[run(
                    format!(
                        "Rule {} · {} · confidence: {} · {}",
                        i.rule_id,
                        i.priority_label,
                        confidence_label(i.confidence),
                        scope_text(i)
                    ),
                    DETAIL.color(MUTED),
                )],
                inner,
            ));
            lines.extend(labelled("Next step:", &i.recommendation, BODY.size(8.5)));
            if !i.shared_resources.is_empty() {
                let shared = i
                    .shared_resources
                    .iter()
                    .take(5)
                    .map(|r| format!("{} (at least {} pages)", r.url, r.pages))
                    .collect::<Vec<_>>()
                    .join("; ");
                lines.extend(labelled("Shared images:", &shared, DETAIL));
                lines.extend(wrap(
                    &[run(
                        "External CSS was not checked; confirm whether space is already reserved.",
                        DETAIL.color(MUTED),
                    )],
                    inner,
                ));
            }
            if i.example_urls.is_empty() {
                let site_evidence = crate::example_evidence(i);
                let details = site_evidence
                    .first()
                    .map(|(_, lines)| lines.as_slice())
                    .unwrap_or(&[]);
                if details.is_empty() {
                    lines.extend(evidence(&["Evidence unavailable".into()], 1, inner));
                } else {
                    lines.extend(evidence(details, 6, inner));
                }
            }
            for u in i.example_urls.iter().take(5) {
                lines.extend(wrap(&[url_run(u, DETAIL)], inner));
                lines.extend(evidence(&evidence_for(i, u), 6, inner));
            }
            b.push(Block::Card {
                lines,
                fill: PANEL,
                border: HAIRLINE,
                accent: None,
            });
        }
    }

    b.push(Block::Heading {
        kicker: "GLOSSARY".into(),
        title: "How to read this report".into(),
    });
    b.extend(bullets(
        &[
            "Severity is how much an issue can hurt visitors or search visibility (critical, high, medium, low, \
             info). Confidence is how sure the engine is that the issue is real. They are separate."
                .into(),
            CONFIDENCE_NOTE.into(),
            "Type: error = confirmed technical fault; best practice = widely accepted recommendation; heuristic = \
             inference that can be wrong; experimental = idea worth testing."
                .into(),
            "Fixed means a later crawl checked the page again and did not see that specific finding any more; it does \
             not prove the whole page is healthy. New means first seen in this crawl. Came back means it was fixed \
             before and returned."
                .into(),
            "Findings come from what the crawler and monitors saw, not from Google. A few checks are inferences, \
             such as near-duplicate pages or thin content: those are marked heuristic and usually carry lower \
             confidence. Google figures appear only when Search Console is connected."
                .into(),
        ],
        BODY.size(9.0),
    ));
    b
}

/// Renders the report as a PDF document.
pub fn render(r: &SiteReport) -> Vec<u8> {
    render_branded(r, &Brand::default())
}

/// Renders the report as a PDF with the given name, link and accent.
pub fn render_branded(r: &SiteReport, brand: &Brand) -> Vec<u8> {
    let blocks = build(r, brand);
    let generated = r.timezone.format(r.generated_at);
    let (pages, tags) = layout(&blocks, &r.website.primary_domain, &generated, brand);
    write_pdf(
        &pages,
        &tags,
        &format!("SEO report: {}", r.website.primary_domain),
        &r.generated_at.format("%Y%m%d%H%M%S").to_string(),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn brand_accepts_only_safe_values() {
        let b = Brand::new(
            "Pastory Joseph",
            Some("https://pastatrade101.com"),
            Some("#f7931a"),
        )
        .unwrap();
        assert_eq!(b.name, "Pastory Joseph");
        assert_eq!(b.url.as_deref(), Some("https://pastatrade101.com"));
        // Orange is too light for small text: the label colour is darker.
        assert!(b.text().0 < b.accent.0);
        assert!(Brand::new("x", None, Some("orange")).is_none());
        let js = Brand::new("x", Some("javascript:alert(1)"), None).unwrap();
        assert_eq!(js.url, None);
        assert_eq!(Brand::new("  ", None, None).unwrap().name, "SEO Check");
    }

    #[test]
    fn wraps_long_urls_inside_the_width() {
        let url = format!("https://www.example.com/{}", "segment/".repeat(40));
        let lines = wrap(&[url_run(&url, BODY)], 200.0);
        assert!(lines.len() > 3);
        for l in &lines {
            assert!(l.width() <= 200.5, "{}", l.width());
        }
        let joined: String = lines
            .iter()
            .flat_map(|l| l.runs.iter().map(|r| r.text.clone()))
            .collect();
        assert_eq!(joined, url, "wrapping must not drop or add characters");
        assert!(lines.iter().all(|l| l
            .runs
            .iter()
            .all(|r| r.link.as_deref() == Some(url.as_str()))));
    }

    #[test]
    fn wraps_words_and_breaks_unbreakable_text() {
        let lines = wrap(&[run("aaaa ".repeat(30), BODY)], 100.0);
        assert!(lines.iter().all(|l| l.width() <= 100.5));
        let solid = wrap(&[run("x".repeat(300), BODY)], 100.0);
        assert!(solid.len() > 1);
        assert!(solid.iter().all(|l| l.width() <= 100.5));
    }

    #[test]
    fn escapes_pdf_strings_and_unsafe_links() {
        assert_eq!(pdf_string("a(b)\\c"), "(a\\(b\\)\\\\c)");
        assert_eq!(pdf_string("é–€"), "(\\351\\226\\200)");
        assert_eq!(pdf_string("日本"), "(??)");
        assert!(url_run("javascript:alert(1)", BODY).link.is_none());
        assert_eq!(
            uri_escape("https://x.test/a b(c)"),
            "https://x.test/a%20b\\(c\\)"
        );
    }

    #[test]
    fn writes_a_valid_file_structure() {
        let mut c = Canvas::new(Brand::default());
        c.place(&plain("Hello"), 0.0);
        c.new_page();
        c.place(&para(vec![url_run("https://example.com/", BODY)]), 0.0);
        c.header_footer("example.com", "2026-12-12 21:04 UTC+03:00");
        let pdf = write_pdf(&c.pages, &c.tags, "t", "20261212180400");
        let text = String::from_utf8_lossy(&pdf).to_string();
        assert!(text.starts_with("%PDF-1.7"));
        // Tagged: structure tree, marked content, decoration as artifacts,
        // and the link tied to a Link element.
        assert!(text.contains("/MarkInfo << /Marked true >>"));
        assert!(text.contains("/Lang (en)"));
        assert!(text.contains("/StructTreeRoot"));
        assert!(text.contains("/S /P "));
        assert!(text.contains("/S /Link "));
        assert!(text.contains("/Type /OBJR"));
        assert!(text.contains("/StructParent 2 "));
        assert!(text.contains("/P <</MCID 0>> BDC"));
        assert!(text.contains("/Artifact BMC"));
        assert!(text.ends_with("%%EOF\n"));
        assert!(text.contains("/Count 2"));
        assert!(text.contains("(Page 1 of 2)"));
        assert!(text.contains("(Page 2 of 2)"));
        assert!(text.contains("(Generated 2026-12-12 21:04 UTC+03:00)"));
        assert!(text.contains("/URI (https://example.com/)"));
        assert!(!text.contains("127.0.0.1"));
        // xref offsets (byte positions) point at the objects.
        let find = |needle: &[u8]| {
            pdf.windows(needle.len())
                .rposition(|w| w == needle)
                .unwrap()
        };
        let sx = find(b"startxref\n") + "startxref\n".len();
        let start: usize = std::str::from_utf8(&pdf[sx..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(pdf[start..].starts_with(b"xref"));
        let table = std::str::from_utf8(&pdf[start..]).unwrap();
        for (n, line) in table.lines().skip(3).take(5).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(
                pdf[off..].starts_with(format!("{} 0 obj", n + 1).as_bytes()),
                "object {} offset",
                n + 1
            );
        }
    }

    #[test]
    fn cards_move_to_the_next_page_instead_of_splitting() {
        let mut c = Canvas::new(Brand::default());
        c.y = PAGE_H - BOTTOM - 40.0;
        let lines = wrap(&[run("word ".repeat(200), BODY)], card_inner());
        let card = Block::Card {
            lines,
            fill: WHITE,
            border: BORDER,
            accent: None,
        };
        c.place(&card, 0.0);
        assert_eq!(c.pages.len(), 2);
        assert!(
            c.pages[0].content.is_empty(),
            "nothing of the card is drawn on the full page"
        );
    }

    #[test]
    fn very_long_cards_split_across_pages() {
        let mut c = Canvas::new(Brand::default());
        let lines = wrap(&[run("word ".repeat(4000), BODY)], card_inner());
        c.place(
            &Block::Card {
                lines,
                fill: WHITE,
                border: BORDER,
                accent: None,
            },
            0.0,
        );
        assert!(c.pages.len() > 1);
        assert!(c.y <= PAGE_H - BOTTOM + 8.5);
    }

    #[test]
    fn headings_are_not_left_alone_at_a_page_bottom() {
        let mut c = Canvas::new(Brand::default());
        c.y = PAGE_H - BOTTOM - 60.0;
        let h = Block::Heading {
            kicker: "K".into(),
            title: "T".into(),
        };
        c.place(&h, 120.0);
        assert_eq!(c.pages.len(), 2, "the heading moves with its content");
    }
}
