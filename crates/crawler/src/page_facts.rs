//! Page facts for AI Answer Readiness (parser version 2): JSON-LD contents,
//! dates, bylines, question headings with the text that follows them, the
//! page region of each link, and forms.
//!
//! Everything is read from the markup as served (or as rendered, for the
//! rendered sample). Nothing is inferred beyond what the markup says: a date
//! is stored as written, with where it came from and what the markup calls
//! it; a name is stored with the markup that labels it as an author.
//! Values are cut short so snapshots stay small.

use std::sync::LazyLock;

use scraper::{ElementRef, Html, Node, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped when the parser stores new facts. Pages stored by an older version
/// are fetched in full (no conditional request) on the next crawl, so every
/// page gets the new facts.
pub const PARSER_VERSION: u32 = 2;

const MAX_ITEMS: usize = 40;
const MAX_QUESTIONS: usize = 30;
const MAX_DATES: usize = 12;
const MAX_BYLINES: usize = 6;
const MAX_TIME_ELEMENTS: usize = 5;
const ANSWER_CHARS: usize = 300;
const NAME_CHARS: usize = 200;
const VALUE_CHARS: usize = 60;

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("static selector")
}

static META: LazyLock<Selector> = LazyLock::new(|| sel("meta"));
static QUESTION_EL: LazyLock<Selector> =
    LazyLock::new(|| sel("h1, h2, h3, h4, h5, h6, summary, dt"));
static HEADINGS: LazyLock<Selector> = LazyLock::new(|| sel("h1, h2, h3, h4, h5, h6"));
static ITEMPROP_DATES: LazyLock<Selector> =
    LazyLock::new(|| sel(r#"[itemprop="datePublished"], [itemprop="dateModified"]"#));
static TIME: LazyLock<Selector> = LazyLock::new(|| sel("time[datetime]"));
static REL_AUTHOR: LazyLock<Selector> = LazyLock::new(|| sel(r#"a[rel~="author"]"#));
static ITEMPROP_AUTHOR: LazyLock<Selector> = LazyLock::new(|| sel(r#"[itemprop="author"]"#));
static ITEMPROP_NAME: LazyLock<Selector> = LazyLock::new(|| sel(r#"[itemprop="name"]"#));
static BYLINE_CLASS: LazyLock<Selector> = LazyLock::new(|| {
    sel(
        r#"[class~="author"], [class*="byline"], [class*="author-name"], [class*="post-author"], [class*="entry-author"]"#,
    )
});
static FORMS: LazyLock<Selector> = LazyLock::new(|| sel("form"));

/// The main facts of one typed JSON-LD node.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SdItem {
    pub types: Vec<String>,
    /// `name`, or `headline` when there is no name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub logo: bool,
    /// Number of `sameAs` links.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub same_as: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telephone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub address: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_published: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers: Vec<String>,
    /// From `offers` (`price` or `lowPrice`), as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// For a `Question`: the start of `acceptedAnswer.text`, tags removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_language: Option<String>,
}

/// A date found in the markup, as written.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DateFact {
    /// `published`, `modified`, or `unspecified` (a date whose meaning the
    /// markup does not say, such as a bare `<time>` element).
    pub kind: String,
    pub value: String,
    /// `meta:<name>`, `itemprop`, `time`, or `json_ld:<Type>`.
    pub source: String,
}

/// A name the markup labels as an author or reviewer. Never checked against
/// anything: it says who the page names, not who wrote it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Byline {
    pub name: String,
    /// `author` or `reviewer`.
    pub role: String,
    /// `meta`, `rel_author`, `itemprop`, `class` or `json_ld`.
    pub source: String,
}

/// A heading (or `<summary>`, `<dt>`) phrased as a question, with the start
/// of the text that follows it in the same section.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct QuestionFact {
    pub question: String,
    /// `h1`…`h6`, `summary` or `dt`.
    pub element: String,
    /// `question_mark` or `question_word`.
    pub form: String,
    /// Up to 300 characters; empty when no text follows before the next
    /// heading.
    pub answer: String,
    pub answer_words: u32,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn text_of(e: &ElementRef<'_>) -> String {
    let mut out = String::new();
    crate::html::visible_text(e, &mut out);
    clean(&out)
}

// ------------------------------------------------------------ JSON-LD

/// Types that only describe a value of another node; their facts are read
/// into the node that holds them (or not needed).
const VALUE_TYPES: &[&str] = &[
    "ImageObject",
    "PostalAddress",
    "GeoCoordinates",
    "ListItem",
    "EntryPoint",
    "SearchAction",
    "ContactPoint",
    "PropertyValue",
    "QuantitativeValue",
    "MonetaryAmount",
    "OpeningHoursSpecification",
    "Answer",
    "Rating",
    "AggregateRating",
    "PriceSpecification",
    "UnitPriceSpecification",
    "Offer",
    "AggregateOffer",
    "ReadAction",
    "Language",
];

/// The main facts of every typed node in one JSON-LD block.
pub fn sd_items(v: &Value) -> Vec<SdItem> {
    let mut out = Vec::new();
    walk(v, &mut out, 0);
    out
}

fn walk(v: &Value, out: &mut Vec<SdItem>, depth: u8) {
    if depth > 8 || out.len() >= MAX_ITEMS {
        return;
    }
    match v {
        Value::Object(m) => {
            let types = types_of(m.get("@type"));
            if !types.is_empty() && !types.iter().all(|t| VALUE_TYPES.contains(&t.as_str())) {
                out.push(item(m, types));
            }
            for (k, child) in m {
                if k != "@context" {
                    walk(child, out, depth + 1);
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                walk(x, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn types_of(v: Option<&Value>) -> Vec<String> {
    let short = |t: &str| t.rsplit('/').next().unwrap_or(t).to_string();
    match v {
        Some(Value::String(t)) => vec![short(t)],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(short).collect(),
        _ => vec![],
    }
}

fn scalar(v: Option<&Value>, n: usize) -> Option<String> {
    match v? {
        Value::String(s) => Some(cut(&clean(s), n)).filter(|s| !s.is_empty()),
        Value::Number(x) => Some(x.to_string()),
        Value::Array(a) => a.iter().find_map(|x| scalar(Some(x), n)),
        _ => None,
    }
}

/// Names from a string, an object with `name`, or an array of either.
fn names(v: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let s = cut(&clean(s), 120);
        if !s.is_empty() && !out.contains(&s) && out.len() < 3 {
            out.push(s);
        }
    };
    match v {
        Some(Value::String(s)) => push(s),
        Some(Value::Object(m)) => {
            if let Some(Value::String(s)) = m.get("name") {
                push(s);
            }
        }
        Some(Value::Array(a)) => {
            for x in a {
                match x {
                    Value::String(s) => push(s),
                    Value::Object(m) => {
                        if let Some(Value::String(s)) = m.get("name") {
                            push(s);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

fn item(m: &serde_json::Map<String, Value>, types: Vec<String>) -> SdItem {
    let offer = match m.get("offers") {
        Some(Value::Array(a)) => a.first().and_then(Value::as_object),
        Some(Value::Object(o)) => Some(o),
        _ => None,
    };
    let answer = match m.get("acceptedAnswer") {
        Some(Value::Object(a)) => {
            scalar(a.get("text"), 2_000).map(|t| cut(&strip_tags(&t), ANSWER_CHARS))
        }
        Some(Value::Array(a)) => a
            .first()
            .and_then(Value::as_object)
            .and_then(|a| scalar(a.get("text"), 2_000))
            .map(|t| cut(&strip_tags(&t), ANSWER_CHARS)),
        _ => None,
    };
    SdItem {
        types,
        name: scalar(m.get("name"), NAME_CHARS).or_else(|| scalar(m.get("headline"), NAME_CHARS)),
        url: scalar(m.get("url"), NAME_CHARS),
        logo: m.contains_key("logo"),
        same_as: match m.get("sameAs") {
            Some(Value::Array(a)) => a.len() as u32,
            Some(Value::String(_)) => 1,
            _ => 0,
        },
        telephone: scalar(m.get("telephone"), VALUE_CHARS),
        email: scalar(m.get("email"), VALUE_CHARS),
        address: m.contains_key("address"),
        date_published: scalar(m.get("datePublished"), VALUE_CHARS),
        date_modified: scalar(m.get("dateModified"), VALUE_CHARS),
        authors: names(m.get("author")),
        reviewers: names(m.get("reviewedBy")),
        price: offer.and_then(|o| {
            scalar(o.get("price"), VALUE_CHARS).or_else(|| scalar(o.get("lowPrice"), VALUE_CHARS))
        }),
        currency: offer.and_then(|o| scalar(o.get("priceCurrency"), 10)),
        answer,
        in_language: scalar(m.get("inLanguage"), 20),
    }
}

/// Removes `<…>` tags (JSON-LD answer text often holds HTML).
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    clean(&out)
}

// ---------------------------------------------------------- meta facts

/// `<meta>` names (or properties) that carry a page date, and what they say.
const META_DATES: &[(&str, &str)] = &[
    ("article:published_time", "published"),
    ("article:modified_time", "modified"),
    ("og:updated_time", "modified"),
    ("date", "unspecified"),
    ("dc.date", "unspecified"),
    ("dc.date.issued", "published"),
    ("dcterms.issued", "published"),
    ("dcterms.created", "published"),
    ("dcterms.modified", "modified"),
    ("last-modified", "modified"),
    ("pubdate", "published"),
    ("publish_date", "published"),
    ("publish-date", "published"),
    ("datepublished", "published"),
    ("datemodified", "modified"),
];

fn looks_like_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://") || s.starts_with('/')
}

/// Dates, bylines and the site name from `<meta>` elements.
pub fn meta_facts(
    doc: &Html,
    dates: &mut Vec<DateFact>,
    bylines: &mut Vec<Byline>,
) -> Option<String> {
    let mut site_name = None;
    for m in doc.select(&META) {
        let v = m.value();
        let key = v
            .attr("property")
            .or_else(|| v.attr("name"))
            .or_else(|| v.attr("itemprop"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let content = clean(v.attr("content").unwrap_or_default());
        if content.is_empty() {
            continue;
        }
        if let Some((_, kind)) = META_DATES.iter().find(|(k, _)| *k == key) {
            push_date(dates, kind, &content, &format!("meta:{key}"));
        } else if (key == "author" || key == "article:author") && !looks_like_url(&content) {
            push_byline(bylines, &content, "author", "meta");
        } else if key == "og:site_name" && site_name.is_none() {
            site_name = Some(cut(&content, NAME_CHARS));
        }
    }
    site_name
}

fn push_date(dates: &mut Vec<DateFact>, kind: &str, value: &str, source: &str) {
    let value = cut(value.trim(), VALUE_CHARS);
    if value.is_empty()
        || dates.len() >= MAX_DATES
        || dates.iter().any(|d| d.kind == kind && d.value == value)
    {
        return;
    }
    dates.push(DateFact {
        kind: kind.to_string(),
        value,
        source: source.to_string(),
    });
}

fn push_byline(bylines: &mut Vec<Byline>, name: &str, role: &str, source: &str) {
    let mut name = clean(name);
    for prefix in [
        "Written by ",
        "written by ",
        "By ",
        "by ",
        "Von ",
        "von ",
        "Par ",
        "par ",
        "Por ",
        "por ",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            name = rest.trim().to_string();
            break;
        }
    }
    let name = cut(name.trim_end_matches([',', '|', '·', '-']).trim(), 120);
    if name.chars().count() < 2
        || name.split_whitespace().count() > 8
        || bylines.len() >= MAX_BYLINES
        || bylines
            .iter()
            .any(|b| b.role == role && b.name.eq_ignore_ascii_case(&name))
    {
        return;
    }
    bylines.push(Byline {
        name,
        role: role.to_string(),
        source: source.to_string(),
    });
}

/// Dates from `itemprop` attributes and `<time datetime>` elements.
pub fn element_dates(doc: &Html, dates: &mut Vec<DateFact>) {
    for e in doc.select(&ITEMPROP_DATES) {
        let v = e.value();
        let kind = if v.attr("itemprop") == Some("dateModified") {
            "modified"
        } else {
            "published"
        };
        let value = v
            .attr("content")
            .or_else(|| v.attr("datetime"))
            .map(str::to_string)
            .unwrap_or_else(|| text_of(&e));
        push_date(dates, kind, &value, "itemprop");
    }
    for t in doc.select(&TIME).take(MAX_TIME_ELEMENTS) {
        if t.value().attr("itemprop").is_some() || region(&t).is_some_and(|r| r != "main") {
            continue;
        }
        let value = t.value().attr("datetime").unwrap_or_default();
        // What the text right around it says, if anything.
        let context = t
            .parent()
            .and_then(ElementRef::wrap)
            .map(|p| text_of(&p).to_lowercase())
            .filter(|s| s.len() <= 160)
            .unwrap_or_default();
        let kind = if [
            "updated",
            "modified",
            "aktualisiert",
            "mis à jour",
            "actualizado",
        ]
        .iter()
        .any(|w| context.contains(w))
        {
            "modified"
        } else if [
            "published",
            "posted",
            "veröffentlicht",
            "publié",
            "publicado",
        ]
        .iter()
        .any(|w| context.contains(w))
        {
            "published"
        } else {
            "unspecified"
        };
        push_date(dates, kind, value, "time");
    }
}

/// JSON-LD dates and names, added after the markup's own.
pub fn json_ld_facts(items: &[SdItem], dates: &mut Vec<DateFact>, bylines: &mut Vec<Byline>) {
    for it in items {
        let t = it.types.first().map(String::as_str).unwrap_or("Thing");
        if let Some(d) = &it.date_published {
            push_date(dates, "published", d, &format!("json_ld:{t}"));
        }
        if let Some(d) = &it.date_modified {
            push_date(dates, "modified", d, &format!("json_ld:{t}"));
        }
        for a in &it.authors {
            push_byline(bylines, a, "author", "json_ld");
        }
        for r in &it.reviewers {
            push_byline(bylines, r, "reviewer", "json_ld");
        }
    }
}

/// Names the markup labels as authors.
pub fn element_bylines(doc: &Html, bylines: &mut Vec<Byline>) {
    for a in doc.select(&REL_AUTHOR) {
        push_byline(bylines, &text_of(&a), "author", "rel_author");
    }
    for e in doc.select(&ITEMPROP_AUTHOR) {
        let name = e
            .select(&ITEMPROP_NAME)
            .next()
            .map(|n| text_of(&n))
            .unwrap_or_else(|| text_of(&e));
        if name.chars().count() <= 120 {
            push_byline(bylines, &name, "author", "itemprop");
        }
    }
    for e in doc.select(&BYLINE_CLASS).take(10) {
        if region(&e).is_some_and(|r| r != "main") {
            continue;
        }
        let name = text_of(&e);
        if name.chars().count() <= 80 {
            push_byline(bylines, &name, "author", "class");
        }
    }
}

pub fn form_count(doc: &Html) -> u32 {
    doc.select(&FORMS).count() as u32
}

// ------------------------------------------------------------- regions

/// The page region of an element: `nav`, `header`, `footer`, `aside` or
/// `main` (from HTML elements or ARIA roles), or None when it sits in none
/// of them. A header or footer inside an article or `<main>` counts as
/// `main`.
pub fn region(el: &ElementRef<'_>) -> Option<&'static str> {
    let mut found: Option<&'static str> = None;
    for anc in el.ancestors() {
        let Some(e) = anc.value().as_element() else {
            continue;
        };
        let role = e.attr("role").unwrap_or_default();
        let r = match (e.name(), role) {
            ("nav", _) | (_, "navigation") => Some("nav"),
            ("aside", _) | (_, "complementary") => Some("aside"),
            ("main", _) | ("article", _) | (_, "main") => Some("main"),
            ("header", _) | (_, "banner") => Some("header"),
            ("footer", _) | (_, "contentinfo") => Some("footer"),
            _ => None,
        };
        match (found, r) {
            (None, Some(x @ ("nav" | "aside" | "main"))) => return Some(x),
            (None, Some(x)) => found = Some(x),
            (Some(_), Some("main")) => return Some("main"),
            _ => {}
        }
    }
    found
}

// ----------------------------------------------------------- questions

/// First words that make a short heading a question even without a
/// question mark (English, German, French, Spanish, Swahili).
/// Question words that open a question only together with a verb such as
/// "is" or "does" ("How much does it cost" is a question, "How a safari
/// works" and "Where the wild speaks" are not).
const WH_WORDS: &[&str] = &[
    "what", "why", "when", "where", "which", "who", "whom", "whose", "how", "wie", "warum", "wann",
    "wo", "welche", "welcher", "welches", "wer", "quel", "quelle", "quels", "quelles", "comment",
    "pourquoi", "quand", "où", "combien", "qué", "cómo", "cuándo", "dónde", "cuál", "cuáles",
    "quién", "cuánto",
];
/// Verbs (and "much", "long" ...) that make a question after a WH word.
const AUX_WORDS: &[&str] = &[
    "is", "are", "was", "were", "do", "does", "did", "can", "could", "should", "will", "would",
    "has", "have", "much", "many", "long", "far", "often", "ist", "sind", "kann", "können",
    "kostet", "kosten", "lange", "viel", "viele", "muss", "müssen", "braucht", "brauche", "wird",
    "soll", "sollte", "gibt", "est", "sont", "faut", "peut", "peux", "coûte", "dure", "es", "son",
    "cuesta", "cuestan", "puedo", "puede", "hay", "debo", "dura", "está", "están",
];
/// A subject right after the WH word marks a topic: "Who we are", "What
/// you need to know".
const SUBJECTS: &[&str] = &[
    "i", "we", "you", "they", "he", "she", "it", "our", "your", "their", "wir", "ich", "du", "ihr",
    "man", "nous", "vous", "on", "ils", "nosotros", "usted", "ustedes",
];
/// Words that open a question by themselves: verbs first ("Is Zanzibar
/// safe for families") and Swahili question words.
const OPENERS: &[&str] = &[
    "can", "could", "do", "does", "did", "is", "are", "should", "will", "would", "kann", "können",
    "gibt", "ist", "je", "nini", "lini", "wapi", "vipi",
];

/// `question_mark`, `question_word`, or None. Conservative: three to 25
/// words. Without a question mark, a heading counts only when a verb opens
/// it ("Is Zanzibar safe for families") or follows the question word
/// ("How much does a safari cost"); topic headings ("When to visit", "Who
/// we are", "How a safari works") and sentences ending with a full stop are
/// not questions.
pub fn question_form(t: &str) -> Option<&'static str> {
    let words: Vec<String> = t
        .split_whitespace()
        .map(|w| {
            w.replace('\u{2019}', "'")
                .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_lowercase()
        })
        .collect();
    if !(3..=25).contains(&words.len()) {
        return None;
    }
    let t = t.trim();
    if t.ends_with('?') || t.ends_with('？') || t.starts_with('¿') {
        return Some("question_mark");
    }
    if words.len() > 15 || t.ends_with([':', '.', '!']) || words[1] == "to" {
        return None;
    }
    let first = words[0].as_str();
    if OPENERS.contains(&first) {
        return Some("question_word");
    }
    // "What's", "How's", "Where's".
    if let Some(stem) = first.strip_suffix("'s") {
        return WH_WORDS.contains(&stem).then_some("question_word");
    }
    let wh = WH_WORDS.contains(&first)
        && !SUBJECTS.contains(&words[1].as_str())
        && words[1..words.len().min(4)]
            .iter()
            .any(|w| AUX_WORDS.contains(&w.as_str()));
    wh.then_some("question_word")
}

/// Question headings outside navigation, header, footer and sidebars, with
/// the text that follows each one.
pub fn questions(doc: &Html) -> Vec<QuestionFact> {
    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for el in doc.select(&QUESTION_EL) {
        if out.len() >= MAX_QUESTIONS {
            break;
        }
        if region(&el).is_some_and(|r| r != "main") {
            continue;
        }
        let name = el.value().name();
        // `<summary><h3>Q?</h3></summary>`: the heading inside is the one
        // counted, so the question is not counted twice.
        if matches!(name, "summary" | "dt") && el.select(&HEADINGS).next().is_some() {
            continue;
        }
        let question = strip_symbols(&text_of(&el));
        let Some(form) = question_form(&question) else {
            continue;
        };
        // The same question repeated on a page (mobile and desktop copies)
        // is counted once.
        if !seen.insert(question.to_lowercase()) {
            continue;
        }
        let answer = match name {
            "summary" => details_answer(&el),
            "dt" => dd_answer(&el),
            _ => following_text(&el),
        };
        let answer = clean(&answer);
        out.push(QuestionFact {
            question: cut(&question, NAME_CHARS),
            element: name.to_string(),
            form: form.to_string(),
            answer_words: answer.split_whitespace().count() as u32,
            answer: cut(&answer, ANSWER_CHARS),
        });
    }
    out
}

fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Text after the heading until the next heading. When the heading is
/// wrapped alone (an accordion button, a title box), the wrapper's
/// following text is used, up to three levels up.
/// The words of `s` that contain a letter or digit: icon text such as "+",
/// "−" or "›" in accordion buttons is dropped.
pub fn strip_symbols(s: &str) -> String {
    s.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text after a heading. When nothing but icons follows it inside its
/// wrapper (an accordion button), the wrapper is climbed, up to four levels.
fn following_text(el: &ElementRef<'_>) -> String {
    let own = strip_symbols(&text_of(el));
    let mut start = *el;
    for _ in 0..4 {
        let mut buf = String::new();
        collect_after(&start, &mut buf);
        let words = strip_symbols(&buf);
        if !words.is_empty() {
            return words;
        }
        match start.parent().and_then(ElementRef::wrap) {
            Some(p) if strip_symbols(&text_of(&p)) == own => start = p,
            _ => break,
        }
    }
    String::new()
}

fn collect_after(start: &ElementRef<'_>, buf: &mut String) {
    for sib in start.next_siblings() {
        if buf.len() > ANSWER_CHARS * 3 {
            return;
        }
        match sib.value() {
            Node::Text(t) => {
                buf.push_str(t);
                buf.push(' ');
            }
            Node::Element(e) => {
                if is_heading(e.name()) || matches!(e.name(), "summary" | "dt") {
                    return;
                }
                let Some(er) = ElementRef::wrap(sib) else {
                    continue;
                };
                if er.select(&HEADINGS).next().is_some() {
                    return;
                }
                crate::html::visible_text(&er, buf);
                buf.push(' ');
            }
            _ => {}
        }
    }
}

/// `<details><summary>Q?</summary>answer…</details>`.
fn details_answer(summary: &ElementRef<'_>) -> String {
    let mut buf = String::new();
    collect_after(summary, &mut buf);
    buf
}

/// `<dt>Q?</dt><dd>answer…</dd>`.
fn dd_answer(dt: &ElementRef<'_>) -> String {
    dt.next_siblings()
        .filter_map(ElementRef::wrap)
        .next()
        .filter(|e| e.value().name() == "dd")
        .map(|e| text_of(&e))
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::html::{extract, PageData};

    fn page(body: &str) -> PageData {
        extract(
            &format!("<html lang=\"en\"><head><title>T</title></head><body>{body}</body></html>"),
            "seointelligencebot",
        )
    }

    #[test]
    fn question_forms_are_conservative() {
        assert_eq!(
            question_form("Is Zanzibar safe for families?"),
            Some("question_mark")
        );
        assert_eq!(
            question_form("How much does a safari cost"),
            Some("question_word")
        );
        assert_eq!(
            question_form("¿Cuándo visitar Tanzania?"),
            Some("question_mark")
        );
        assert_eq!(question_form("When to visit Tanzania"), None);
        assert_eq!(question_form("How to book"), None);
        assert_eq!(question_form("Need help?"), None);
        assert_eq!(question_form("Our safaris"), None);
        assert_eq!(
            question_form("When is the best time to visit"),
            Some("question_word")
        );
        assert_eq!(
            question_form("Which safari is right for us"),
            Some("question_word")
        );
        assert_eq!(
            question_form("Can I bring my children on safari"),
            Some("question_word")
        );
        assert_eq!(
            question_form("What\u{2019}s included in the price"),
            Some("question_word")
        );
        assert_eq!(
            question_form("Where the wild speaks, we know how to listen."),
            None
        );
        assert_eq!(
            question_form("How a Private Tanzania Safari With Emnel Works"),
            None
        );
        assert_eq!(question_form("Who we are"), None);
        assert_eq!(question_form("What guests said about this safari"), None);
        assert_eq!(question_form("What you need to know"), None);
    }

    #[test]
    fn questions_keep_the_text_that_follows_them() {
        let d = page(
            r#"<nav><h3>Need any help planning?</h3></nav>
            <main>
              <h2>How much does a safari cost?</h2>
              <p>Most of our private safaris cost between 250 and 600 US dollars per person per day.</p>
              <h2>Is Zanzibar safe for families?</h2>
              <h2>What should I pack?</h2><p>Light layers.</p>
              <div class="faq"><button><h3>Can I travel in April?</h3></button>
                <div class="panel"><p>Yes. April is the long rains, so roads can be muddy but parks are quiet and green.</p></div></div>
              <div class="faq-item"><button class="faq-q"><h3>How long does the drive take?</h3><span>+</span><span>−</span></button>
                <div class="faq-a"><p>About four hours on tarmac from Arusha, with a stop for lunch on the way.</p></div></div>
              <details class="faq-item"><summary><h3>Who will our guide be?</h3><span aria-hidden="true"><span>+</span><span>-</span></span></summary>
                <p>One of our own guides, who plans the route with you and stays with you for the whole trip.</p></details>
              <h2>How much does a safari cost?</h2><p>Repeated for the mobile layout.</p>
              <details><summary>Do you offer airport transfers?</summary><p>Yes, every package includes a transfer from Kilimanjaro airport.</p></details>
              <dl><dt>Which parks do you visit?</dt><dd>Serengeti, Ngorongoro, Tarangire and Lake Manyara on most routes.</dd></dl>
            </main>"#,
        );
        let q: Vec<(&str, u32)> = d
            .questions
            .iter()
            .map(|q| (q.question.as_str(), q.answer_words))
            .collect();
        assert_eq!(q.len(), 8, "{q:?}");
        assert!(q[0].0.starts_with("How much") && q[0].1 >= 10);
        // Followed directly by another heading: no answer.
        assert_eq!(q[1], ("Is Zanzibar safe for families?", 0));
        assert_eq!(q[2], ("What should I pack?", 2));
        // Accordion: the heading sits alone in a button; the panel answers.
        assert!(q[3].1 >= 10, "{q:?}");
        // Accordion with icon spans: the icons are not the question or the
        // answer; the panel after the button is.
        assert_eq!(q[4].0, "How long does the drive take?");
        assert!(q[4].1 >= 10, "{q:?}");
        // `<summary><h3>…</h3> + -</summary><p>answer</p>`: counted once, as
        // the h3, with the paragraph after the summary as its answer; the
        // repeated "How much" heading is not counted again.
        assert_eq!(q[5].0, "Who will our guide be?");
        assert_eq!(d.questions[5].element, "h3");
        assert!(q[5].1 >= 10, "{q:?}");
        assert_eq!(q.iter().filter(|x| x.0.starts_with("How much")).count(), 1);
        assert_eq!(d.questions[6].element, "summary");
        assert!(q[6].1 >= 8);
        assert_eq!(d.questions[7].element, "dt");
        assert!(d.questions[7].answer.starts_with("Serengeti"));
        // The question in the navigation is not counted.
        assert!(!q.iter().any(|(t, _)| t.contains("Need any help")));
    }

    #[test]
    fn json_ld_contents_dates_and_bylines_are_read_as_written() {
        let d = extract(
            r#"<html><head>
            <meta property="article:published_time" content="2026-01-10T08:00:00Z">
            <meta name="author" content="Asha Mrema">
            <meta property="og:site_name" content="Fixture Safaris">
            <script type="application/ld+json">{"@context":"https://schema.org","@graph":[
              {"@type":"TravelAgency","name":"Fixture Safaris","url":"https://fixture.example/","logo":"https://fixture.example/l.png",
               "sameAs":["https://facebook.com/f","https://instagram.com/f"],"telephone":"+255 700 000 000","address":{"@type":"PostalAddress","addressLocality":"Arusha"}},
              {"@type":"BlogPosting","headline":"Best time to visit the Serengeti","datePublished":"2026-01-10","dateModified":"2026-03-02",
               "author":{"@type":"Person","name":"Asha Mrema"},"reviewedBy":[{"@type":"Person","name":"Juma Said"}]},
              {"@type":"FAQPage","mainEntity":[{"@type":"Question","name":"Do I need a visa?","acceptedAnswer":{"@type":"Answer","text":"<p>Most visitors <b>do</b>.</p>"}}]},
              {"@type":"TouristTrip","name":"5-day safari","offers":{"@type":"Offer","price":1250,"priceCurrency":"USD"}}
            ]}</script>
            <script type="application/ld+json">{ broken</script>
            </head><body>
            <article><header><p class="byline">By Asha Mrema</p>
              <p>Updated <time datetime="2026-03-02">2 March 2026</time></p></header>
              <p><a rel="author" href="/team/asha">Asha Mrema</a></p></article>
            <footer><time datetime="2020-01-01">2020</time></footer>
            <form action="/enquire"></form>
            </body></html>"#,
            "seointelligencebot",
        );
        assert_eq!(d.parser_version, PARSER_VERSION);
        assert_eq!(d.form_count, 1);
        assert_eq!(d.site_name.as_deref(), Some("Fixture Safaris"));
        let items: Vec<&SdItem> = d
            .structured_data
            .iter()
            .flat_map(|s| s.items.iter())
            .collect();
        let agency = items.iter().find(|i| i.types[0] == "TravelAgency").unwrap();
        assert!(agency.logo && agency.address);
        assert_eq!(agency.same_as, 2);
        assert_eq!(agency.telephone.as_deref(), Some("+255 700 000 000"));
        // Value types (PostalAddress, Offer, Answer) are read into their owner.
        assert!(!items
            .iter()
            .any(|i| i.types[0] == "PostalAddress" || i.types[0] == "Offer"));
        let post = items.iter().find(|i| i.types[0] == "BlogPosting").unwrap();
        assert_eq!(
            post.name.as_deref(),
            Some("Best time to visit the Serengeti")
        );
        assert_eq!(post.reviewers, vec!["Juma Said".to_string()]);
        let q = items.iter().find(|i| i.types[0] == "Question").unwrap();
        assert_eq!(q.answer.as_deref(), Some("Most visitors do ."));
        let trip = items.iter().find(|i| i.types[0] == "TouristTrip").unwrap();
        assert_eq!(
            (trip.price.as_deref(), trip.currency.as_deref()),
            (Some("1250"), Some("USD"))
        );
        assert!(d
            .structured_data
            .iter()
            .any(|s| !s.valid && s.items.is_empty()));

        let kinds: Vec<(&str, &str, &str)> = d
            .dates
            .iter()
            .map(|x| (x.kind.as_str(), x.value.as_str(), x.source.as_str()))
            .collect();
        assert!(kinds.contains(&(
            "published",
            "2026-01-10T08:00:00Z",
            "meta:article:published_time"
        )));
        assert!(
            kinds.contains(&("modified", "2026-03-02", "time")),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&("modified", "2026-03-02", "json_ld:BlogPosting"))
                || kinds.iter().any(|k| k.0 == "modified" && k.2 == "time")
        );
        // A date in the footer is not a page date.
        assert!(!kinds.iter().any(|k| k.1 == "2020-01-01"));

        let names: Vec<(&str, &str, &str)> = d
            .bylines
            .iter()
            .map(|b| (b.name.as_str(), b.role.as_str(), b.source.as_str()))
            .collect();
        assert_eq!(names[0], ("Asha Mrema", "author", "meta"));
        assert!(names.contains(&("Juma Said", "reviewer", "json_ld")));
        // The same author from several sources is kept once.
        assert_eq!(names.iter().filter(|n| n.0 == "Asha Mrema").count(), 1);
    }

    #[test]
    fn links_record_the_page_region() {
        let d = page(
            r#"<header><a href="/">Home</a><nav><a href="/about">About</a></nav></header>
            <main><article><header><a href="/blog">Blog</a></header><a href="https://www.tanzaniaparks.go.tz/">Parks</a></article></main>
            <aside><a href="/offers">Offers</a></aside>
            <div><a href="/loose">Loose</a></div>
            <footer><a href="/contact">Contact</a></footer>"#,
        );
        let r: Vec<(&str, Option<&str>)> = d
            .links
            .iter()
            .map(|l| (l.href.as_str(), l.region.as_deref()))
            .collect();
        assert_eq!(
            r,
            vec![
                ("/", Some("header")),
                ("/about", Some("nav")),
                ("/blog", Some("main")),
                ("https://www.tanzaniaparks.go.tz/", Some("main")),
                ("/offers", Some("aside")),
                ("/loose", None),
                ("/contact", Some("footer")),
            ]
        );
    }

    #[test]
    fn snapshots_stored_before_version_two_still_load() {
        let old = serde_json::json!({
            "title": "Old", "title_count": 1, "meta_description": null, "meta_description_count": 0,
            "meta_robots": [], "canonicals": [], "headings": [[1, "Old"]], "lang": "en", "viewport": null,
            "hreflang": [], "links": [{"href": "/a", "text": "A", "nofollow": false}], "images": [], "resources": [],
            "structured_data": [{"valid": true, "types": ["Organization"], "error": null}],
            "rel_next": null, "rel_prev": null, "base_href": null, "has_breadcrumb": false,
            "text": "Old text", "word_count": 2
        });
        let d: PageData = serde_json::from_value(old).unwrap();
        assert_eq!(d.parser_version, 0);
        assert!(d.questions.is_empty() && d.links[0].region.is_none());
        assert!(d.structured_data[0].items.is_empty());
        // Empty facts are not written back, so snapshots stay small.
        let v = serde_json::to_value(page("<p>Short page.</p>")).unwrap();
        assert!(v.get("questions").is_none() && v.get("dates").is_none());
        assert_eq!(v["parser_version"], PARSER_VERSION);
    }
}
