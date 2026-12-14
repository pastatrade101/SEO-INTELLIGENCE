//! Extraction of SEO-relevant data from an HTML document.

use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

use crate::page_facts;
pub use crate::page_facts::{Byline, DateFact, QuestionFact, SdItem, PARSER_VERSION};

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("static selector")
}

static TITLE: LazyLock<Selector> = LazyLock::new(|| sel("head title, title"));
static META: LazyLock<Selector> = LazyLock::new(|| sel("meta"));
static LINK: LazyLock<Selector> = LazyLock::new(|| sel("link[href]"));
static HEADINGS: LazyLock<Selector> = LazyLock::new(|| sel("h1, h2, h3, h4, h5, h6"));
static ANCHORS: LazyLock<Selector> = LazyLock::new(|| sel("a[href]"));
static IMAGES: LazyLock<Selector> = LazyLock::new(|| sel("img"));
static SCRIPTS_SRC: LazyLock<Selector> =
    LazyLock::new(|| sel("script[src], iframe[src], audio[src], video[src], source[src]"));
static JSON_LD: LazyLock<Selector> = LazyLock::new(|| sel(r#"script[type="application/ld+json"]"#));
static HTML_EL: LazyLock<Selector> = LazyLock::new(|| sel("html"));
static BASE: LazyLock<Selector> = LazyLock::new(|| sel("base[href]"));
static BODY: LazyLock<Selector> = LazyLock::new(|| sel("body"));
static SCRIPTS: LazyLock<Selector> = LazyLock::new(|| sel("script"));
static APP_ROOT: LazyLock<Selector> = LazyLock::new(|| {
    sel("body #root, body #app, body #__next, body #__nuxt, body #___gatsby, body #svelte, body [ng-version], body [data-reactroot], body [data-server-rendered]")
});
static BREADCRUMB: LazyLock<Selector> = LazyLock::new(|| {
    sel(r#"nav[aria-label*="readcrumb"], [itemtype*="BreadcrumbList"], .breadcrumb, .breadcrumbs"#)
});

/// Cap on stored visible text per page.
pub const MAX_TEXT_CHARS: usize = 100_000;
const MAX_LINKS: usize = 2_000;
const MAX_IMAGES: usize = 500;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LinkOut {
    pub href: String,
    pub text: String,
    pub nofollow: bool,
    /// Page region of the link: `nav`, `header`, `footer`, `aside` or `main`
    /// (parser version 2; None when in none of them or parsed earlier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ImageOut {
    pub src: String,
    pub alt: Option<String>,
    pub width: Option<String>,
    pub height: Option<String>,
    pub lazy: bool,
    /// Inline style reserves the image's space (CSS `aspect-ratio`, or both
    /// `width` and `height`). Stylesheet rules cannot be seen here.
    #[serde(default)]
    pub style_reserves_space: bool,
    /// CSS classes can help a person verify stylesheet sizing.
    #[serde(default)]
    pub class: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Hreflang {
    pub lang: String,
    pub href: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StructuredData {
    pub valid: bool,
    pub types: Vec<String>,
    pub error: Option<String>,
    /// Main facts of each typed node (parser version 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SdItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PageData {
    pub title: Option<String>,
    pub title_count: u32,
    pub meta_description: Option<String>,
    pub meta_description_count: u32,
    /// Directives from `<meta name="robots">` and our own bot name, lowercase.
    pub meta_robots: Vec<String>,
    pub canonicals: Vec<String>,
    pub headings: Vec<(u8, String)>,
    pub lang: Option<String>,
    pub viewport: Option<String>,
    pub hreflang: Vec<Hreflang>,
    pub links: Vec<LinkOut>,
    pub images: Vec<ImageOut>,
    /// `src`/`href` of scripts, stylesheets, frames and media (for mixed content).
    pub resources: Vec<String>,
    pub structured_data: Vec<StructuredData>,
    pub rel_next: Option<String>,
    pub rel_prev: Option<String>,
    pub base_href: Option<String>,
    pub has_breadcrumb: bool,
    pub text: String,
    pub word_count: u32,
    /// Number of `<script>` elements (inline and external).
    #[serde(default)]
    pub script_count: u32,
    /// The body holds a typical JavaScript framework mount point (`#root`,
    /// `#app`, `#__next`, `#__nuxt`, `#___gatsby`, `[ng-version]`, …).
    #[serde(default)]
    pub js_app_root: bool,
    /// [`PARSER_VERSION`] of the parser that read this page; 0 for pages
    /// stored before versions were recorded. Facts below need version 2.
    #[serde(default)]
    pub parser_version: u32,
    /// Dates in the markup, as written, with their source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dates: Vec<DateFact>,
    /// Names the markup labels as authors or reviewers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bylines: Vec<Byline>,
    /// Headings phrased as questions, with the text that follows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionFact>,
    #[serde(default)]
    pub form_count: u32,
    /// `og:site_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_name: Option<String>,
}

impl PageData {
    /// The raw HTML looks like a shell that JavaScript fills in: a framework
    /// mount point (or many scripts) with very little server-rendered text.
    /// Findings about missing content on such pages describe the raw HTML
    /// only; a rendered view may differ.
    pub fn js_dependent(&self) -> bool {
        (self.js_app_root && self.word_count < 150)
            || (self.script_count >= 5 && self.word_count < 50 && self.links.len() < 5)
    }

    pub fn h1s(&self) -> impl Iterator<Item = &str> {
        self.headings
            .iter()
            .filter(|(l, _)| *l == 1)
            .map(|(_, t)| t.as_str())
    }
    pub fn noindex(&self) -> bool {
        self.meta_robots
            .iter()
            .any(|d| d == "noindex" || d == "none")
    }
    pub fn nofollow(&self) -> bool {
        self.meta_robots
            .iter()
            .any(|d| d == "nofollow" || d == "none")
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn element_text(e: &ElementRef<'_>) -> String {
    clean(&e.text().collect::<String>())
}

/// `robots_token` is the lowercased bot name whose meta tag also applies.
pub fn extract(html: &str, robots_token: &str) -> PageData {
    let doc = Html::parse_document(html);
    let mut d = PageData::default();

    for t in doc.select(&TITLE) {
        d.title_count += 1;
        if d.title.is_none() {
            d.title = Some(element_text(&t));
        }
    }

    for m in doc.select(&META) {
        let v = m.value();
        let name = v.attr("name").unwrap_or_default().to_ascii_lowercase();
        let content = v.attr("content").unwrap_or_default();
        match name.as_str() {
            "description" => {
                d.meta_description_count += 1;
                if d.meta_description.is_none() {
                    d.meta_description = Some(clean(content));
                }
            }
            "viewport" => d.viewport = Some(content.to_string()),
            n if n == "robots" || n == robots_token => {
                for dir in content.split(',') {
                    let dir = dir.trim().to_ascii_lowercase();
                    if !dir.is_empty() && !d.meta_robots.contains(&dir) {
                        d.meta_robots.push(dir);
                    }
                }
            }
            _ => {}
        }
    }

    for l in doc.select(&LINK) {
        let v = l.value();
        let rel = v.attr("rel").unwrap_or_default().to_ascii_lowercase();
        let href = v.attr("href").unwrap_or_default().trim().to_string();
        let rels: Vec<&str> = rel.split_whitespace().collect();
        if rels.contains(&"canonical") {
            d.canonicals.push(href.clone());
        }
        if rels.contains(&"alternate") {
            if let Some(lang) = v.attr("hreflang") {
                d.hreflang.push(Hreflang {
                    lang: lang.trim().to_ascii_lowercase(),
                    href: href.clone(),
                });
            }
        }
        if rels.contains(&"next") && d.rel_next.is_none() {
            d.rel_next = Some(href.clone());
        }
        if rels.contains(&"prev") && d.rel_prev.is_none() {
            d.rel_prev = Some(href.clone());
        }
        if rels
            .iter()
            .any(|r| matches!(*r, "stylesheet" | "preload" | "icon"))
        {
            d.resources.push(href);
        }
    }

    for h in doc.select(&HEADINGS) {
        let level = h
            .value()
            .name()
            .as_bytes()
            .get(1)
            .map(|b| b - b'0')
            .unwrap_or(0);
        d.headings.push((level, element_text(&h)));
    }

    for a in doc.select(&ANCHORS).take(MAX_LINKS) {
        let v = a.value();
        let rel = v.attr("rel").unwrap_or_default().to_ascii_lowercase();
        let mut text = element_text(&a);
        if text.is_empty() {
            // Image links: use the image alt text as the anchor.
            text = a
                .select(&IMAGES)
                .filter_map(|i| i.value().attr("alt"))
                .map(clean)
                .next()
                .unwrap_or_default();
        }
        d.links.push(LinkOut {
            href: v.attr("href").unwrap_or_default().trim().to_string(),
            text: text.chars().take(300).collect(),
            nofollow: rel
                .split_whitespace()
                .any(|r| matches!(r, "nofollow" | "ugc" | "sponsored")),
            region: page_facts::region(&a).map(str::to_string),
        });
    }

    for i in doc.select(&IMAGES).take(MAX_IMAGES) {
        let v = i.value();
        let src = v
            .attr("src")
            .or_else(|| v.attr("data-src"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if src.is_empty() || src.starts_with("data:") {
            continue;
        }
        d.images.push(ImageOut {
            src,
            alt: v.attr("alt").map(clean),
            width: v.attr("width").map(str::to_string),
            height: v.attr("height").map(str::to_string),
            lazy: v
                .attr("loading")
                .map(|l| l.eq_ignore_ascii_case("lazy"))
                .unwrap_or(false),
            style_reserves_space: v.attr("style").map(style_reserves_space).unwrap_or(false),
            class: v.attr("class").map(clean),
        });
    }

    for s in doc.select(&SCRIPTS_SRC) {
        if let Some(src) = s.value().attr("src") {
            d.resources.push(src.trim().to_string());
        }
    }
    d.resources.extend(d.images.iter().map(|i| i.src.clone()));

    for s in doc.select(&JSON_LD) {
        let raw: String = s.text().collect();
        d.structured_data
            .push(match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(v) => {
                    let mut types = Vec::new();
                    collect_types(&v, &mut types, 0);
                    StructuredData {
                        valid: true,
                        types,
                        error: None,
                        items: page_facts::sd_items(&v),
                    }
                }
                Err(e) => StructuredData {
                    valid: false,
                    types: vec![],
                    error: Some(e.to_string()),
                    items: vec![],
                },
            });
    }

    d.lang = doc
        .select(&HTML_EL)
        .next()
        .and_then(|h| h.value().attr("lang"))
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty());
    d.base_href = doc
        .select(&BASE)
        .next()
        .and_then(|b| b.value().attr("href"))
        .map(str::to_string);
    d.has_breadcrumb = doc.select(&BREADCRUMB).next().is_some()
        || d.structured_data
            .iter()
            .any(|s| s.types.iter().any(|t| t == "BreadcrumbList"));

    d.script_count = doc
        .select(&SCRIPTS)
        .filter(|s| s.value().attr("type") != Some("application/ld+json"))
        .count() as u32;
    d.js_app_root = doc.select(&APP_ROOT).next().is_some();

    d.parser_version = PARSER_VERSION;
    d.site_name = page_facts::meta_facts(&doc, &mut d.dates, &mut d.bylines);
    page_facts::element_dates(&doc, &mut d.dates);
    page_facts::element_bylines(&doc, &mut d.bylines);
    let items: Vec<SdItem> = d
        .structured_data
        .iter()
        .flat_map(|s| s.items.iter().cloned())
        .collect();
    page_facts::json_ld_facts(&items, &mut d.dates, &mut d.bylines);
    d.questions = page_facts::questions(&doc);
    d.form_count = page_facts::form_count(&doc);

    let mut text = String::new();
    if let Some(body) = doc.select(&BODY).next() {
        visible_text(&body, &mut text);
    }
    let text = clean(&text);
    d.word_count = text.split_whitespace().count() as u32;
    d.text = text.chars().take(MAX_TEXT_CHARS).collect();
    d
}

/// True when an inline style gives the element a fixed box: `aspect-ratio`,
/// or explicit `width` and `height` (not `auto`).
fn style_reserves_space(style: &str) -> bool {
    let mut w = false;
    let mut h = false;
    for decl in style.split(';') {
        let mut kv = decl.splitn(2, ':');
        let k = kv.next().unwrap_or("").trim().to_ascii_lowercase();
        let v = kv.next().unwrap_or("").trim().to_ascii_lowercase();
        if v.is_empty() || v == "auto" {
            continue;
        }
        match k.as_str() {
            "aspect-ratio" => return true,
            "width" => w = true,
            "height" => h = true,
            _ => {}
        }
    }
    w && h
}

fn collect_types(v: &serde_json::Value, out: &mut Vec<String>, depth: u8) {
    if depth > 6 || out.len() > 50 {
        return;
    }
    match v {
        serde_json::Value::Object(m) => {
            match m.get("@type") {
                Some(serde_json::Value::String(t)) => push_type(out, t),
                Some(serde_json::Value::Array(a)) => {
                    for t in a.iter().filter_map(|x| x.as_str()) {
                        push_type(out, t);
                    }
                }
                _ => {}
            }
            for (k, child) in m {
                if k != "@context" {
                    collect_types(child, out, depth + 1);
                }
            }
        }
        serde_json::Value::Array(a) => {
            for x in a {
                collect_types(x, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn push_type(out: &mut Vec<String>, t: &str) {
    let t = t.rsplit('/').next().unwrap_or(t).to_string();
    if !out.contains(&t) {
        out.push(t);
    }
}

pub(crate) fn visible_text(el: &ElementRef<'_>, out: &mut String) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                out.push_str(t);
                out.push(' ');
            }
            Node::Element(e) => {
                if matches!(
                    e.name(),
                    "script" | "style" | "noscript" | "template" | "svg" | "head"
                ) {
                    continue;
                }
                if let Some(c) = ElementRef::wrap(child) {
                    visible_text(&c, out);
                }
            }
            _ => {}
        }
        if out.len() > MAX_TEXT_CHARS * 4 {
            return;
        }
    }
}

/// SHA-256 of the visible text, lowercase hex: exact-duplicate detection
/// and change detection.
pub fn content_hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.to_lowercase().as_bytes()))
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// splitmix64 finaliser: spreads FNV's weak low-bit mixing over all bits,
/// which SimHash needs (every bit is a vote).
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// 64-bit SimHash over word 3-shingles, for near-duplicate detection.
/// `None` when the text is too short to be meaningful.
pub fn simhash(text: &str) -> Option<u64> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect();
    if words.len() < 20 {
        return None;
    }
    let mut v = [0i32; 64];
    for w in words.windows(3) {
        let h = mix(fnv1a(w.join(" ").as_bytes()));
        for (i, slot) in v.iter_mut().enumerate() {
            if h >> i & 1 == 1 {
                *slot += 1;
            } else {
                *slot -= 1;
            }
        }
    }
    let mut out = 0u64;
    for (i, s) in v.iter().enumerate() {
        if *s > 0 {
            out |= 1 << i;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<!doctype html><html lang="en"><head>
<title>  Safari Tours | Acme  </title>
<meta name="description" content="Guided   safari tours.">
<meta name="robots" content="noindex, NOFOLLOW">
<meta name="viewport" content="width=device-width">
<link rel="canonical" href="https://acme.org/tours">
<link rel="alternate" hreflang="sw" href="https://acme.org/sw/tours">
<link rel="stylesheet" href="http://cdn.acme.org/a.css">
<script type="application/ld+json">{"@context":"https://schema.org","@type":"TouristTrip","offers":{"@type":"Offer"}}</script>
<script type="application/ld+json">{ broken </script>
</head><body>
<nav aria-label="Breadcrumb"><a href="/">Home</a></nav>
<h1>Safari tours</h1><h3>Skipped level</h3>
<p>Visit the <a href="/parks/serengeti" rel="nofollow">Serengeti National Park</a> today.</p>
<a href="/img-link"><img src="/i.jpg" alt="Elephant herd"></a>
<img src="/x.png" width="10">
<script>var hidden = "not text";</script>
</body></html>"#;

    #[test]
    fn extracts_fields() {
        let d = extract(PAGE, "seointelligencebot");
        assert_eq!(d.title.as_deref(), Some("Safari Tours | Acme"));
        assert_eq!(d.meta_description.as_deref(), Some("Guided safari tours."));
        assert!(d.noindex() && d.nofollow());
        assert_eq!(d.canonicals, vec!["https://acme.org/tours".to_string()]);
        assert_eq!(d.hreflang[0].lang, "sw");
        assert_eq!(
            d.headings,
            vec![
                (1, "Safari tours".to_string()),
                (3, "Skipped level".to_string())
            ]
        );
        assert_eq!(d.lang.as_deref(), Some("en"));
        assert!(d.has_breadcrumb);
        assert_eq!(d.links.len(), 3);
        assert!(d.links[1].nofollow);
        assert_eq!(d.links[2].text, "Elephant herd");
        assert_eq!(d.images.len(), 2);
        assert_eq!(d.images[1].alt, None);
        assert!(d
            .resources
            .contains(&"http://cdn.acme.org/a.css".to_string()));
        assert_eq!(d.structured_data.len(), 2);
        assert!(d.structured_data[0].valid);
        assert_eq!(
            d.structured_data[0].types,
            vec!["TouristTrip".to_string(), "Offer".to_string()]
        );
        assert!(!d.structured_data[1].valid);
        assert!(d.text.contains("Serengeti National Park"));
        assert!(!d.text.contains("not text"));
        assert_eq!(
            d.script_count, 1,
            "JSON-LD blocks are not counted as scripts"
        );
        assert!(!d.js_app_root);
        assert!(!d.js_dependent());
    }

    #[test]
    fn detects_javascript_shells() {
        let shell = r#"<html><head><title>App</title></head><body><div id="root"></div>
            <script src="/a.js"></script><script src="/b.js"></script></body></html>"#;
        let d = extract(shell, "bot");
        assert!(d.js_app_root);
        assert_eq!(d.script_count, 2);
        assert!(d.js_dependent());

        // A server-rendered page with a mount point and real text is not a shell.
        let words = "word ".repeat(400);
        let ssr = format!(
            r#"<html><body><div id="__next"><h1>Title</h1><p>{words}</p></div></body></html>"#
        );
        assert!(!extract(&ssr, "bot").js_dependent());
    }

    #[test]
    fn inline_styles_that_reserve_image_space() {
        assert!(style_reserves_space("aspect-ratio: 16 / 9"));
        assert!(style_reserves_space("width:300px; height: 200px"));
        assert!(!style_reserves_space("width: 300px"));
        assert!(!style_reserves_space("width:auto;height:auto"));
        let d = extract(
            r#"<body><img src="/a.jpg" style="aspect-ratio:4/3;width:100%"><img src="/b.jpg"></body>"#,
            "bot",
        );
        assert!(d.images[0].style_reserves_space);
        assert!(!d.images[1].style_reserves_space);
    }

    #[test]
    fn simhash_near_duplicates() {
        let base = "the quick brown fox jumps over the lazy dog while the farmer watches from the old wooden fence near the river bank at dawn every single morning of the long summer";
        let similar = base.replace("dawn", "sunrise");
        let other = "completely different text about mountain climbing equipment ropes harnesses carabiners and safety procedures for beginners learning in indoor gyms before going outdoors in spring";
        let a = simhash(base).expect("a");
        let b = simhash(&similar).expect("b");
        let c = simhash(other).expect("c");
        assert!((a ^ b).count_ones() < (a ^ c).count_ones());
        assert!((a ^ c).count_ones() > 10);
        assert_eq!(simhash("too short"), None);
        assert_eq!(content_hash("A b"), content_hash("a b"));
    }
}
