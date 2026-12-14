//! AI Answer Readiness, phase 2: content checks. They read the page facts
//! stored by parser version 2 ([`seo_crawler::page_facts`]: JSON-LD
//! contents, dates, bylines, question headings with the text that follows,
//! link regions, forms) and the visible text of the raw HTML.
//!
//! Like phase 1 these checks are separate from the SEO findings and the
//! health score, and have no score. Every one of them describes what the
//! markup and the visible text say. None of them judges whether content is
//! accurate, complete, original, current or written by an expert, and none
//! says that a page will be shown or cited anywhere.
//!
//! Rules, in short (details next to each check):
//! - **Questions and direct answers**: a heading, `<summary>` or `<dt>` of
//!   3-25 words that ends with a question mark, or a short one that starts
//!   with a question word ("When to visit" and "How to book" are topics, not
//!   questions). The answer is the text that follows before the next
//!   heading; 10 words or more counts as an answer right below it.
//! - **Business and author information**: names and contact details found
//!   in JSON-LD, `og:site_name`, `tel:`/`mailto:`/WhatsApp links and
//!   bylines. "Not found in the pages checked" never means "does not exist".
//! - **Freshness**: published, modified and other dates exactly as the
//!   markup or visible text labels them, kept apart from the crawl date.
//!   Only contradictions are flagged; a missing date is not.
//! - **Structured-data contents**: JSON-LD values compared with the visible
//!   text of the same page where a direct comparison is possible (FAQ
//!   questions, prices, article headlines).
//! - **Practical tour facts**: on pages that look like a tour (JSON-LD
//!   `TouristTrip` or `Trip`, or a URL such as `/tours/<name>`): duration,
//!   price and currency, inclusions, exclusions, an itinerary and a way to
//!   book or ask, as written. Missing facts are suggestions, not problems;
//!   only possible formatting problems (a zero price, template code) need
//!   review.
//! - **Sources**: links from the main content of article-like pages to
//!   other websites. Links are counted, never opened or judged.
//! - **Multilingual pages**: `lang` and hreflang, linking to the existing
//!   hreflang findings; only a page whose `lang` disagrees with its own
//!   hreflang entry is new here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use url::Url;

use crate::answer_readiness::{related, Check, Confidence, Status, EXAMPLES, IDENTITY_TYPES};
use crate::model::{Dataset, PageInput};
use crate::placeholder;
use seo_crawler::html::{PageData, QuestionFact, SdItem, PARSER_VERSION};
use seo_crawler::page_facts::{question_form, strip_symbols};

/// Words right below a question heading that count as an answer there.
pub const ANSWER_MIN_WORDS: u32 = 10;
/// Article-like pages needed before "no outside sources" is worth a review.
pub const SOURCES_MIN_PAGES: usize = 3;
/// Pages whose visible text is searched for the business name.
/// Names shown in the evidence: the site's own first, then up to 9 others.
const NAME_LIST_MAX: usize = 10;
const NAME_SAMPLE: usize = 25;

/// What the content checks need from the analysis.
pub struct Ctx<'a> {
    pub ds: &'a Dataset,
    /// Readable pages (HTML, 2xx).
    pub readable: &'a [&'a PageInput],
    pub placeholders: &'a placeholder::Detection,
    pub not_readable: u64,
    pub observed_at: Option<String>,
    /// Date of the crawl, to recognise dates later than it.
    pub crawl_date: Option<NaiveDate>,
    pub finding_counts: &'a BTreeMap<&'static str, u64>,
    pub crawl_complete: bool,
}

/// One page with what it needs: its URL and its raw-HTML facts.
struct Page<'a> {
    url: &'a str,
    html: &'a PageData,
    fetched_at: Option<&'a str>,
    p: &'a PageInput,
}

impl<'a> Page<'a> {
    fn v2(&self) -> bool {
        self.html.parser_version >= PARSER_VERSION
    }
    fn items(&self) -> impl Iterator<Item = &'a SdItem> {
        self.html
            .structured_data
            .iter()
            .filter(|s| s.valid)
            .flat_map(|s| s.items.iter())
    }
    fn has_type(&self, types: &[&str]) -> bool {
        self.html
            .structured_data
            .iter()
            .any(|s| s.types.iter().any(|t| types.contains(&t.as_str())))
    }
    fn segments(&self) -> Vec<String> {
        Url::parse(self.url)
            .ok()
            .and_then(|u| {
                u.path_segments().map(|s| {
                    s.filter(|x| !x.is_empty())
                        .map(|x| x.to_lowercase())
                        .collect()
                })
            })
            .unwrap_or_default()
    }
    fn lower_text(&self) -> String {
        self.html.text.to_lowercase()
    }
}

/// Runs the phase 2 checks.
pub fn checks(cx: &Ctx<'_>) -> Vec<Check> {
    let pages: Vec<Page<'_>> = cx
        .readable
        .iter()
        .filter(|p| !cx.placeholders.flagged.contains_key(&p.page_id))
        .filter_map(|p| {
            p.html.as_ref().map(|h| Page {
                url: p.final_url.as_deref().unwrap_or(&p.url),
                html: h,
                fetched_at: p.fetched_at.as_deref(),
                p,
            })
        })
        .collect();
    vec![
        question_check(cx, &pages),
        business_check(cx, &pages),
        freshness_check(cx, &pages),
        sd_contents_check(cx, &pages),
        tour_facts_check(cx, &pages),
        sources_check(cx, &pages),
        multilingual_check(cx, &pages),
    ]
}

fn base_check(
    cx: &Ctx<'_>,
    id: &'static str,
    title: &'static str,
    confidence: Confidence,
) -> Check {
    Check {
        id,
        title,
        status: Status::NotApplicable,
        confidence,
        summary: String::new(),
        evidence: json!({}),
        suggested_action: String::new(),
        observed_at: cx.observed_at.clone(),
        method: "raw_html",
        not_rechecked: cx.not_readable,
        related_findings: vec![],
    }
}

/// Pages read by an older parser lack the phase 2 facts.
fn split_v2<'a, 'b>(pages: &'b [Page<'a>]) -> (Vec<&'b Page<'a>>, usize) {
    let v2: Vec<&Page<'_>> = pages.iter().filter(|p| p.v2()).collect();
    let older = pages.len() - v2.len();
    (v2, older)
}

fn older_parser_check(mut c: Check, older: usize, what: &str) -> Check {
    c.status = Status::NotChecked;
    c.summary = format!(
        "Not checked: the {older} page(s) of this crawl were stored by an older version of the page reader, which did not record {what}."
    );
    c.suggested_action =
        "Run a new check: every page is then read in full with the current version.".into();
    c.evidence = json!({"older_parser_pages": older, "parser_version_needed": PARSER_VERSION});
    c
}

fn excerpt(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        out.push('…');
    }
    out
}

/// Lowercase, letters and digits only, single spaces: for comparing a
/// value with the visible text.
fn norm(s: &str) -> String {
    let mapped: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ----------------------------------------------------- 3. questions

fn question_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let c = base_check(
        cx,
        "question_answers",
        "Questions and direct answers",
        Confidence::Heuristic,
    );
    let (v2, older) = split_v2(pages);
    if v2.is_empty() {
        return older_parser_check(c, older, "question headings");
    }
    let mut c = c;
    let mut pages_with = 0usize;
    let mut total = 0usize;
    let mut answered = 0usize;
    let mut short = 0usize;
    let mut none = 0usize;
    let mut answered_ex: Vec<Value> = Vec::new();
    let mut missing_ex: Vec<Value> = Vec::new();
    for p in &v2 {
        // The current rule is applied again, so a stricter rule needs no
        // refetch of pages stored before it.
        // Each question once per page (first copy kept).
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let qs: Vec<&QuestionFact> = p
            .html
            .questions
            .iter()
            .filter(|q| {
                let text = strip_symbols(&q.question);
                question_form(&text).is_some() && seen.insert(text.to_lowercase())
            })
            .collect();
        if qs.is_empty() {
            continue;
        }
        pages_with += 1;
        for q in qs {
            total += 1;
            if q.answer_words >= ANSWER_MIN_WORDS {
                answered += 1;
                if answered_ex.len() < EXAMPLES {
                    answered_ex.push(json!({
                        "url": p.url, "question": strip_symbols(&q.question), "element": q.element,
                        "answer_excerpt": excerpt(&q.answer, 160), "answer_words": q.answer_words,
                    }));
                }
            } else {
                if q.answer_words == 0 {
                    none += 1;
                } else {
                    short += 1;
                }
                if missing_ex.len() < EXAMPLES {
                    missing_ex.push(json!({
                        "url": p.url, "question": strip_symbols(&q.question), "element": q.element,
                        "answer_excerpt": excerpt(&q.answer, 160), "answer_words": q.answer_words,
                    }));
                }
            }
        }
    }
    c.evidence = json!({
        "pages_checked": v2.len(),
        "older_parser_pages": older,
        "pages_with_questions": pages_with,
        "questions": total,
        "answered_right_below": answered,
        "short_text_below": short,
        "no_text_below": none,
        "answer_min_words": ANSWER_MIN_WORDS,
        "answered_examples": answered_ex,
        "unanswered_examples": missing_ex,
        "rules": "A heading, <summary> or <dt> of 3-25 words that ends with a question mark, or a short one that starts with a question word. Topic headings such as \"When to visit\" are not counted. The answer is the text that follows before the next heading.",
        "not_checked": "Whether an answer is accurate, complete or original was not checked.",
    });
    if total == 0 {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "No headings phrased as questions were found on the {} page(s) checked. That is fine: pages do not need questions or an FAQ.",
            v2.len()
        );
        c.suggested_action = "Nothing required. Where visitors ask the same questions, a heading with the question and a short answer right below it can help readers.".into();
        return c;
    }
    c.status = if answered == total {
        Status::Passed
    } else {
        Status::NeedsReview
    };
    c.summary = format!(
        "{total} question heading(s) on {pages_with} page(s). {answered} have an answer of {ANSWER_MIN_WORDS}+ words right below, {short} only a few words and {none} no text before the next heading."
    );
    c.suggested_action = if answered == total {
        "Nothing to change. Keep the first sentence below each question a direct answer.".into()
    } else {
        "Where a heading asks a question, answer it in the first sentence or two right below it, then add detail. A writing suggestion, not a ranking factor; accordions that load answers with JavaScript may look empty here.".into()
    };
    c
}

// ------------------------------------------ 4. business and authors

const ARTICLE_TYPES: &[&str] = &[
    "Article",
    "BlogPosting",
    "NewsArticle",
    "Report",
    "ScholarlyArticle",
    "TechArticle",
];
const ARTICLE_PATHS: &[&str] = &[
    "blog",
    "news",
    "article",
    "articles",
    "guide",
    "guides",
    "journal",
    "stories",
    "story",
    "travel-guide",
    "insights",
    "magazine",
];

/// An article or blog post: JSON-LD says so, or the URL is one level below
/// a blog-like section (not the section's own listing page).
fn article_like(p: &Page<'_>) -> bool {
    if p.has_type(ARTICLE_TYPES) {
        return true;
    }
    let s = p.segments();
    s.len() >= 2 && ARTICLE_PATHS.contains(&s[0].as_str())
}

fn contact_links(p: &Page<'_>) -> (bool, bool, bool) {
    let mut tel = false;
    let mut mail = false;
    let mut chat = false;
    for l in &p.html.links {
        let h = l.href.to_ascii_lowercase();
        tel |= h.starts_with("tel:");
        mail |= h.starts_with("mailto:");
        chat |= h.contains("wa.me/") || h.contains("whatsapp.com/");
    }
    (tel, mail, chat)
}

fn business_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let c = base_check(
        cx,
        "business_author",
        "Business and author information",
        Confidence::Heuristic,
    );
    let (v2, older) = split_v2(pages);
    if v2.is_empty() {
        return older_parser_check(c, older, "names, bylines and contact links");
    }
    let mut c = c;
    // Names from identity JSON-LD and og:site_name. A site can name other
    // organizations too (clients in a portfolio, partners, listed
    // businesses), so the names are ranked: og:site_name first, then a name
    // on the start page, then the name on the most pages.
    #[derive(Default)]
    struct NameInfo {
        sources: BTreeSet<String>,
        pages: usize,
        on_start: bool,
    }
    let start = cx.ds.site.start_url.trim_end_matches('/');
    let mut names: BTreeMap<String, NameInfo> = BTreeMap::new();
    for p in &v2 {
        let is_start =
            p.url.trim_end_matches('/') == start || p.p.url.trim_end_matches('/') == start;
        let mut here: BTreeSet<String> = BTreeSet::new();
        for it in p.items() {
            let Some(t) = it.types.iter().find(|t| {
                IDENTITY_TYPES.contains(&t.as_str())
                    && t.as_str() != "WebSite"
                    && t.as_str() != "Person"
            }) else {
                continue;
            };
            if let Some(n) = &it.name {
                names
                    .entry(n.clone())
                    .or_default()
                    .sources
                    .insert(format!("JSON-LD {t}"));
                here.insert(n.clone());
            }
        }
        if let Some(n) = &p.html.site_name {
            names
                .entry(n.clone())
                .or_default()
                .sources
                .insert("og:site_name".into());
            here.insert(n.clone());
        }
        for n in here {
            let e = names.entry(n).or_default();
            e.pages += 1;
            e.on_start |= is_start;
        }
    }
    let mut ranked: Vec<(&String, &NameInfo)> = names.iter().collect();
    ranked.sort_by(|a, b| {
        let og = |x: &NameInfo| x.sources.contains("og:site_name");
        og(b.1)
            .cmp(&og(a.1))
            .then(b.1.on_start.cmp(&a.1.on_start))
            .then(b.1.pages.cmp(&a.1.pages))
            .then(a.0.cmp(b.0))
    });
    let primary: Option<&String> = ranked.first().map(|(n, _)| *n);
    // Contact fields count only on entries that carry the site's own name,
    // so a client's or partner's telephone is not taken for the site's.
    let mut identity_fields: BTreeMap<&'static str, usize> = BTreeMap::new();
    for p in &v2 {
        for it in p.items() {
            let own = primary.is_some_and(|n| it.name.as_ref() == Some(n));
            if !own
                || !it
                    .types
                    .iter()
                    .any(|t| IDENTITY_TYPES.contains(&t.as_str()))
            {
                continue;
            }
            for (k, present) in [
                ("url", it.url.is_some()),
                ("logo", it.logo),
                ("same_as", it.same_as > 0),
                ("telephone", it.telephone.is_some()),
                ("email", it.email.is_some()),
                ("address", it.address),
            ] {
                if present {
                    *identity_fields.entry(k).or_default() += 1;
                }
            }
        }
    }
    // Visible-text comparison on a sample keeps the work small.
    let sample: Vec<String> = if names.is_empty() {
        vec![]
    } else {
        v2.iter()
            .take(NAME_SAMPLE)
            .map(|p| norm(&p.html.text))
            .collect()
    };
    let name_list: Vec<Value> = ranked
        .iter()
        .take(NAME_LIST_MAX)
        .enumerate()
        .map(|(i, (n, info))| {
            let key = norm(n);
            let visible = sample
                .iter()
                .filter(|t| !key.is_empty() && t.contains(&key))
                .count();
            json!({
                "name": n,
                "likely_site_name": i == 0,
                "sources": info.sources,
                "pages": info.pages,
                "on_start_page": info.on_start,
                "visible_on_sampled_pages": visible,
                "sampled_pages": sample.len(),
            })
        })
        .collect();
    let (mut tel, mut mail, mut chat) = (0usize, 0usize, 0usize);
    for p in &v2 {
        let (t, m, w) = contact_links(p);
        tel += t as usize;
        mail += m as usize;
        chat += w as usize;
    }
    let ld_contact =
        identity_fields.contains_key("telephone") || identity_fields.contains_key("email");
    let articles: Vec<&&Page<'_>> = v2.iter().filter(|p| article_like(p)).collect();
    let with_author = articles
        .iter()
        .filter(|p| p.html.bylines.iter().any(|b| b.role == "author"))
        .count();
    let with_reviewer = articles
        .iter()
        .filter(|p| p.html.bylines.iter().any(|b| b.role == "reviewer"))
        .count();
    let with_date = articles
        .iter()
        .filter(|p| p.html.dates.iter().any(|d| d.kind != "unspecified"))
        .count();
    let author_examples: Vec<Value> = articles
        .iter()
        .filter(|p| !p.html.bylines.is_empty())
        .take(EXAMPLES)
        .map(|p| json!({"url": p.url, "bylines": p.html.bylines}))
        .collect();
    let no_author_examples: Vec<Value> = articles
        .iter()
        .filter(|p| p.html.bylines.is_empty())
        .take(EXAMPLES)
        .map(|p| json!({"url": p.url}))
        .collect();
    c.evidence = json!({
        "pages_checked": v2.len(),
        "older_parser_pages": older,
        "business_names": name_list,
        "identity_fields": identity_fields,
        "phone_link_pages": tel,
        "email_link_pages": mail,
        "whatsapp_link_pages": chat,
        "article_like_pages": articles.len(),
        "articles_with_author": with_author,
        "articles_with_reviewer": with_reviewer,
        "articles_with_publication_date": with_date,
        "author_examples": author_examples,
        "articles_without_author_examples": no_author_examples,
        "not_checked": "Credentials, experience, licences and trustworthiness are never checked or inferred. A missing byline says nothing about who wrote a page.",
        "crawl_complete": cx.crawl_complete,
    });
    let has_name = !names.is_empty();
    let has_contact = tel + mail + chat > 0 || ld_contact;
    let scope = if cx.crawl_complete {
        "in the pages checked"
    } else {
        "in the pages checked (the crawl was partial)"
    };
    let mut parts: Vec<String> = Vec::new();
    match ranked.first() {
        Some((n, info)) => {
            let from: Vec<&str> = [
                info.sources
                    .contains("og:site_name")
                    .then_some("og:site_name"),
                info.sources
                    .iter()
                    .any(|s| s.starts_with("JSON-LD"))
                    .then_some("structured data"),
                info.on_start.then_some("the start page"),
            ]
            .into_iter()
            .flatten()
            .collect();
            parts.push(format!(
                "Site name \u{201c}{n}\u{201d} found in {}.",
                from.join(", ")
            ));
            if ranked.len() > 1 {
                let others = ranked.len() - 1;
                let listed = others.min(NAME_LIST_MAX - 1);
                parts.push(format!(
                    "{others} other organization name(s) also appear in the structured data, for example clients or partners; {} listed in the evidence.",
                    if listed == others {
                        "they are".to_string()
                    } else {
                        format!("the first {listed} are")
                    }
                ));
            }
        }
        None => parts.push(format!(
            "No business name found in structured data or og:site_name {scope}."
        )),
    }
    if has_contact {
        parts.push(format!(
            "Contact links: phone on {tel}, e-mail on {mail}, WhatsApp on {chat} page(s){}.",
            if ld_contact {
                "; contact details also in JSON-LD"
            } else {
                ""
            }
        ));
    } else {
        parts.push(format!("No phone, e-mail or WhatsApp link found {scope}."));
    }
    if !articles.is_empty() {
        parts.push(format!(
            "{with_author} of {} article-like page(s) name an author in the markup; a missing name says nothing about who wrote them.",
            articles.len()
        ));
    }
    c.summary = parts.join(" ");
    c.status = if has_name && has_contact {
        Status::Passed
    } else {
        Status::NeedsReview
    };
    c.suggested_action = if has_name && has_contact {
        "Nothing required. Where it helps readers, name who wrote or reviewed guides and articles, and keep the business details the same everywhere they appear.".into()
    } else {
        "Show who runs the site and how to reach them on every page (for example in the footer), and describe the business in Organization or LocalBusiness JSON-LD. Not found here does not mean it does not exist: check the pages by hand.".into()
    };
    c
}

// ------------------------------------------------------- 5. freshness

/// Parses dates as written: RFC 3339, ISO dates, and English text dates
/// ("12 March 2026", "March 12, 2026", "12th Mar 2026").
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.date_naive());
    }
    if let Some(head) = s.get(..10) {
        if let Ok(d) = NaiveDate::parse_from_str(head, "%Y-%m-%d") {
            return Some(d);
        }
    }
    if let Ok(d) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Some(d.date());
    }
    let words: Vec<String> = s
        .split_whitespace()
        .take(4)
        .map(|w| {
            let w = w.trim_end_matches(['.', ';', ')', '|']);
            // 12th, 1st, 2nd, 3rd → 12, 1, 2, 3
            let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() && ["st", "nd", "rd", "th"].contains(&&w[digits.len()..]) {
                digits
            } else {
                w.to_string()
            }
        })
        .collect();
    for n in [3usize, 4] {
        if words.len() < n {
            continue;
        }
        let cand = words[..n].join(" ");
        let cand = cand.trim_end_matches(',');
        for f in [
            "%d %B %Y",
            "%B %d, %Y",
            "%B %d %Y",
            "%d %b %Y",
            "%b %d, %Y",
            "%b %d %Y",
        ] {
            if let Ok(d) = NaiveDate::parse_from_str(cand, f) {
                return Some(d);
            }
        }
    }
    None
}

/// Labels in the visible text that introduce a date, and what they say.
const TEXT_DATE_MARKERS: &[(&str, &str)] = &[
    ("last updated", "modified"),
    ("updated on", "modified"),
    ("updated:", "modified"),
    ("zuletzt aktualisiert", "modified"),
    ("aktualisiert am", "modified"),
    ("mis à jour le", "modified"),
    ("actualizado el", "modified"),
    ("published on", "published"),
    ("published:", "published"),
    ("posted on", "published"),
    ("veröffentlicht am", "published"),
    ("publié le", "published"),
    ("publicado el", "published"),
];

/// Dates the visible text introduces with a label such as "Last updated".
pub fn text_dates(text: &str) -> Vec<(&'static str, String)> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    for (marker, kind) in TEXT_DATE_MARKERS {
        let mut from = 0;
        while let Some(i) = lower[from..].find(marker) {
            let start = from + i + marker.len();
            from = start;
            let rest: String = lower[start..]
                .trim_start_matches([':', ' ', '-'])
                .chars()
                .take(40)
                .collect();
            if parse_date(&rest).is_some() && out.len() < 6 {
                out.push((*kind, rest.trim().to_string()));
            }
            if out.len() >= 6 {
                return out;
            }
        }
    }
    out
}

/// Words that mark content which goes out of date (prices, fees, entry
/// rules, schedules, seasons).
const TIME_SENSITIVE: &[&str] = &[
    "park fee",
    "park fees",
    "entry fee",
    "conservation fee",
    "visa",
    "entry requirement",
    "yellow fever",
    "vaccination",
    "timetable",
    "schedule",
    "best time to visit",
    "season",
    "price",
    "prices",
    "rates",
];

fn time_sensitive(p: &Page<'_>) -> Vec<&'static str> {
    let t = p.lower_text();
    let mut hits: Vec<&'static str> = TIME_SENSITIVE
        .iter()
        .copied()
        .filter(|w| contains_word(&t, w))
        .collect();
    if !prices(&p.html.text).is_empty() {
        hits.push("a price");
    }
    hits.truncate(4);
    hits
}

fn contains_word(hay: &str, w: &str) -> bool {
    let mut from = 0;
    while let Some(i) = hay[from..].find(w) {
        let s = from + i;
        let e = s + w.len();
        let before = hay[..s]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = hay[e..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        from = e;
    }
    false
}

fn freshness_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let mut c = base_check(
        cx,
        "freshness",
        "Publication and update dates",
        Confidence::Observed,
    );
    let (_, older) = split_v2(pages);
    let mut with_published = 0usize;
    let mut with_modified = 0usize;
    let mut with_other = 0usize;
    let mut problems: Vec<Value> = Vec::new();
    let mut dated_examples: Vec<Value> = Vec::new();
    let mut sensitive: Vec<Value> = Vec::new();
    let mut sensitive_n = 0usize;
    for p in pages {
        // (kind, value as written, where, parsed)
        let mut ds: Vec<(String, String, String, Option<NaiveDate>)> = p
            .html
            .dates
            .iter()
            .map(|d| {
                (
                    d.kind.clone(),
                    d.value.clone(),
                    d.source.clone(),
                    parse_date(&d.value),
                )
            })
            .collect();
        for (kind, raw) in text_dates(&p.html.text) {
            let parsed = parse_date(&raw);
            ds.push((kind.to_string(), raw, "visible_text".into(), parsed));
        }
        let published: Vec<&(String, String, String, Option<NaiveDate>)> =
            ds.iter().filter(|d| d.0 == "published").collect();
        let modified: Vec<&(String, String, String, Option<NaiveDate>)> =
            ds.iter().filter(|d| d.0 == "modified").collect();
        with_published += usize::from(!published.is_empty());
        with_modified += usize::from(!modified.is_empty());
        with_other += usize::from(published.is_empty() && modified.is_empty() && !ds.is_empty());
        if !ds.is_empty() && dated_examples.len() < EXAMPLES {
            dated_examples.push(json!({
                "url": p.url,
                "dates": ds.iter().map(|d| json!({"kind": d.0, "value": d.1, "source": d.2})).collect::<Vec<_>>(),
                "crawled_at": p.fetched_at,
            }));
        }
        let first_pub = published.iter().filter_map(|d| d.3).min();
        let last_mod = modified.iter().filter_map(|d| d.3).max();
        let mut why: Vec<String> = Vec::new();
        let first_mod = modified.iter().filter_map(|d| d.3).min();
        if let (Some(a), Some(b)) = (first_pub, first_mod) {
            if b < a {
                why.push(format!("updated date {b} is before the published date {a}"));
            }
        }
        let pub_days: BTreeSet<NaiveDate> = published.iter().filter_map(|d| d.3).collect();
        if pub_days.len() > 1 {
            let first = pub_days.iter().next().copied();
            let last = pub_days.iter().next_back().copied();
            if let (Some(a), Some(b)) = (first, last) {
                if (b - a).num_days() > 1 {
                    why.push(format!(
                        "sources give different published dates ({a} and {b})"
                    ));
                }
            }
        }
        if let Some(crawl) = cx.crawl_date {
            if let Some(d) = ds
                .iter()
                .filter(|d| d.0 != "unspecified")
                .filter_map(|d| d.3)
                .find(|d| (*d - crawl).num_days() > 1)
            {
                why.push(format!(
                    "a published or updated date ({d}) is later than the crawl"
                ));
            }
        }
        if !why.is_empty() && problems.len() < EXAMPLES {
            problems.push(json!({"url": p.url, "problems": why}));
        }
        let hits = time_sensitive(p);
        if !hits.is_empty() {
            sensitive_n += 1;
            if sensitive.len() < EXAMPLES {
                let latest = last_mod.or(first_pub);
                sensitive.push(json!({"url": p.url, "mentions": hits, "latest_date": latest.map(|d| d.to_string())}));
            }
        }
    }
    let dated = with_published + with_modified + with_other;
    c.evidence = json!({
        "pages_checked": pages.len(),
        "older_parser_pages": older,
        "pages_with_published_date": with_published,
        "pages_with_updated_date": with_modified,
        "pages_with_other_dates": with_other,
        "dated_examples": dated_examples,
        "problems": problems,
        "time_sensitive_pages": sensitive_n,
        "time_sensitive_examples": sensitive,
        "crawl_date": cx.crawl_date.map(|d| d.to_string()),
        "note": "Published and updated dates are read from the markup and the visible text, exactly as labelled. The crawl date is when this check fetched the page, not when it was written. Dates were not changed.",
    });
    let older_note = if older > 0 {
        format!(" Markup dates of {older} page(s) stored by an older reader version were not read.")
    } else {
        String::new()
    };
    if !problems.is_empty() {
        c.status = Status::NeedsReview;
        c.summary = format!(
            "{} page(s) have dates that contradict each other or lie after the crawl. {with_published} page(s) show a published date and {with_modified} an updated date.{older_note}",
            problems.len()
        );
        c.suggested_action = "Check the listed dates by hand and correct the markup or the visible text where they disagree. Do not change dates without a real update.".into();
    } else if dated == 0 {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "No publication or update dates found on the {} page(s) checked. That alone does not mean the content is outdated.{older_note}",
            pages.len()
        );
        c.suggested_action = if sensitive_n > 0 {
            format!("{sensitive_n} page(s) mention prices, fees, entry rules, schedules or seasons: review them periodically. Where it helps readers, show when such a page was last reviewed.")
        } else {
            "Nothing required.".into()
        };
    } else {
        c.status = Status::Passed;
        c.summary = format!(
            "{with_published} page(s) show a published date and {with_modified} an updated date; no contradictions found.{older_note}"
        );
        c.suggested_action = if sensitive_n > 0 {
            format!("Nothing to correct. {sensitive_n} page(s) mention prices, fees, entry rules, schedules or seasons: review them periodically and update the date only after a real review.")
        } else {
            "Nothing to correct.".into()
        };
    }
    c
}

// ------------------------------------------- 6. structured-data contents

fn number_variants(raw: &str) -> Vec<String> {
    let digits: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let whole = digits
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_start_matches('0')
        .to_string();
    if whole.is_empty() {
        return vec![];
    }
    let mut grouped = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let mut v = vec![
        whole.clone(),
        grouped.clone(),
        grouped.replace(',', "."),
        grouped.replace(',', " "),
    ];
    v.dedup();
    v
}

fn sd_contents_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let c = base_check(
        cx,
        "structured_data_contents",
        "Structured data compared with the visible text",
        Confidence::Observed,
    );
    let (v2, older) = split_v2(pages);
    if v2.is_empty() {
        return older_parser_check(c, older, "JSON-LD values");
    }
    let mut c = c;
    c.related_findings = related(cx.finding_counts, |r| r.starts_with("structured_data."));
    let with_items: Vec<&&Page<'_>> = v2.iter().filter(|p| p.items().next().is_some()).collect();
    if with_items.is_empty() {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "No valid JSON-LD with typed items on the {} page(s) checked.",
            v2.len()
        );
        c.suggested_action = "Nothing required: structured data is optional and never guarantees rich results or AI citations.".into();
        c.evidence = json!({"pages_checked": v2.len(), "older_parser_pages": older});
        return c;
    }
    let mut faq_total = 0usize;
    let mut faq_hidden: Vec<Value> = Vec::new();
    let mut faq_hidden_n = 0usize;
    let mut price_total = 0usize;
    let mut price_hidden: Vec<Value> = Vec::new();
    let mut price_hidden_n = 0usize;
    let mut headline_total = 0usize;
    let mut headline_hidden: Vec<Value> = Vec::new();
    let mut headline_hidden_n = 0usize;
    let mut skipped_js = 0usize;
    for p in &with_items {
        if p.p.js_dependent() {
            skipped_js += 1;
            continue;
        }
        let text = norm(&p.html.text);
        let title = norm(p.html.title.as_deref().unwrap_or_default());
        for it in p.items() {
            let is = |t: &str| it.types.iter().any(|x| x == t);
            if is("Question") {
                if let Some(q) = &it.name {
                    faq_total += 1;
                    let k = norm(q);
                    if !k.is_empty() && !text.contains(&k) {
                        faq_hidden_n += 1;
                        if faq_hidden.len() < EXAMPLES {
                            faq_hidden.push(json!({"url": p.url, "question": q}));
                        }
                    }
                }
            }
            if let Some(price) = &it.price {
                price_total += 1;
                let variants = number_variants(price);
                let seen = variants.is_empty()
                    || variants.iter().any(|v| p.html.text.contains(v.as_str()));
                if !seen {
                    price_hidden_n += 1;
                    if price_hidden.len() < EXAMPLES {
                        price_hidden.push(json!({"url": p.url, "type": it.types.first(), "price": price, "currency": it.currency}));
                    }
                }
            }
            if ARTICLE_TYPES.iter().any(|t| is(t)) {
                if let Some(h) = &it.name {
                    headline_total += 1;
                    let k = norm(h);
                    if !k.is_empty() && !text.contains(&k) && !title.contains(&k) {
                        headline_hidden_n += 1;
                        if headline_hidden.len() < EXAMPLES {
                            headline_hidden.push(json!({"url": p.url, "headline": h}));
                        }
                    }
                }
            }
        }
    }
    let mismatches = faq_hidden_n + price_hidden_n + headline_hidden_n;
    c.evidence = json!({
        "pages_checked": v2.len(),
        "older_parser_pages": older,
        "pages_with_items": with_items.len(),
        "javascript_pages_skipped": skipped_js,
        "faq_questions": faq_total,
        "faq_questions_not_visible": faq_hidden_n,
        "faq_examples": faq_hidden,
        "prices": price_total,
        "prices_not_visible": price_hidden_n,
        "price_examples": price_hidden,
        "headlines": headline_total,
        "headlines_not_visible": headline_hidden_n,
        "headline_examples": headline_hidden,
        "scope": "Values were compared with the visible raw-HTML text of the same page: FAQ questions, offer prices and article headlines. Full Schema.org validation, Google rich-result eligibility and all other values were not checked.",
    });
    if mismatches > 0 {
        c.status = Status::NeedsReview;
        c.summary = format!(
            "Not found in the page's visible text: {faq_hidden_n} of {faq_total} FAQ question(s), {price_hidden_n} of {price_total} price(s), {headline_hidden_n} of {headline_total} headline(s)."
        );
        c.suggested_action = "Check the listed pages: structured data should describe what the page shows. Update the JSON-LD or the visible text so they match. A value shown in a different format (another currency, a rounded price) may be fine.".into();
    } else {
        c.status = Status::Passed;
        c.summary = format!(
            "JSON-LD values match the visible text where compared: {faq_total} FAQ question(s), {price_total} price(s), {headline_total} headline(s) on {} page(s).",
            with_items.len()
        );
        c.suggested_action = "Nothing to change. Keep structured data in step with the visible text when pages change.".into();
    }
    c
}

// ---------------------------------------------- 8. practical tour facts

const TOUR_TYPES: &[&str] = &["TouristTrip", "Trip"];
const TOUR_PATHS: &[&str] = &[
    "tour",
    "tours",
    "safari",
    "safaris",
    "trip",
    "trips",
    "package",
    "packages",
    "itinerary",
    "itineraries",
    "trek",
    "treks",
    "trekking",
    "climb",
    "climbs",
    "excursion",
    "excursions",
    "holiday",
    "holidays",
    "day-trips",
    "day-tours",
];

/// A page that appears to describe one tour: JSON-LD `TouristTrip`/`Trip`,
/// or a URL with a tour-like section followed by a name (`/tours/<name>`,
/// not the `/tours/` listing).
fn tour_like(p: &Page<'_>) -> bool {
    if p.has_type(TOUR_TYPES) {
        return true;
    }
    let s = p.segments();
    s.iter()
        .take(s.len().saturating_sub(1))
        .any(|x| TOUR_PATHS.contains(&x.as_str()))
}

const DURATION_UNITS: &[&str] = &[
    "day", "days", "night", "nights", "tag", "tage", "tagen", "jour", "jours", "nuit", "nuits",
    "día", "días", "dia", "dias", "noche", "noches",
];

fn small_number(s: &str) -> bool {
    s.parse::<u32>().is_ok_and(|n| (1..=90).contains(&n))
}

/// The first duration as written: "5-day", "5 days", "3 nights", "siku 5".
pub fn duration(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, ',' | '.' | ':' | ';' | '(' | ')' | '|')))
        .collect();
    for (i, w) in words.iter().enumerate() {
        if let Some((n, unit)) = w.split_once('-') {
            if small_number(n) && DURATION_UNITS.contains(&unit) {
                return Some((*w).to_string());
            }
        }
        if small_number(w) {
            if let Some(next) = words.get(i + 1) {
                if DURATION_UNITS.contains(next) {
                    return Some(format!("{w} {next}"));
                }
            }
        }
        if *w == "siku" && words.get(i + 1).is_some_and(|n| small_number(n)) {
            return Some(format!("siku {}", words[i + 1]));
        }
    }
    None
}

const CURRENCY_CODES: &[&str] = &[
    "USD", "US$", "EUR", "GBP", "TZS", "TSH", "Tsh", "KES", "KSH", "Ksh", "UGX", "RWF", "ZAR",
    "CHF", "CAD", "AUD",
];
const CURRENCY_SYMBOLS: &[char] = &['$', '€', '£'];

/// A price as written, its currency marker, and whether it reads as zero or
/// as broken template output.
#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub raw: String,
    pub currency: String,
    pub zero: bool,
    pub broken: bool,
}

fn number_like(s: &str) -> Option<String> {
    let s = s.trim_end_matches([',', '.', ';', ':', ')', '*', '/']);
    if s.is_empty() || !s.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    s.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | '\''))
        .then(|| s.to_string())
}

fn broken_value(s: &str) -> bool {
    let l = s.to_lowercase();
    l == "nan" || l == "undefined" || l == "null" || l.starts_with("{{") || l.starts_with("[object")
}

/// Prices in the text: a currency symbol or code next to a number. Up to
/// ten, as written.
pub fn prices(text: &str) -> Vec<Price> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<Price> = Vec::new();
    let mut push = |raw: String, currency: &str, value: &str| {
        let zero = value.chars().filter(char::is_ascii_digit).all(|c| c == '0');
        if out.len() < 10 {
            out.push(Price {
                raw,
                currency: currency.to_string(),
                zero,
                broken: false,
            });
        }
    };
    let mut broken: Vec<Price> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        // "$1,250", "$ 1,250", "€900", "US$1,200"
        let (sym, rest) = if let Some(r) = w.strip_prefix("US$") {
            ("US$", r)
        } else if let Some(c) = w.chars().next().filter(|c| CURRENCY_SYMBOLS.contains(c)) {
            (&w[..c.len_utf8()], &w[c.len_utf8()..])
        } else {
            ("", "")
        };
        if !sym.is_empty() {
            let value = if rest.is_empty() {
                words.get(i + 1).copied().unwrap_or_default()
            } else {
                rest
            };
            if let Some(n) = number_like(value) {
                push(format!("{sym}{n}"), sym, &n);
            } else if broken_value(value) && broken.len() < 5 {
                broken.push(Price {
                    raw: format!("{sym}{value}"),
                    currency: sym.into(),
                    zero: false,
                    broken: true,
                });
            }
            continue;
        }
        let code = w.trim_matches(|c: char| matches!(c, ',' | '.' | ':' | '(' | ')'));
        if CURRENCY_CODES.contains(&code) {
            if let Some(n) = words.get(i + 1).and_then(|x| number_like(x)) {
                push(format!("{code} {n}"), code, &n);
            } else if let Some(n) = i.checked_sub(1).and_then(|j| number_like(words[j])) {
                push(format!("{n} {code}"), code, &n);
            } else if words.get(i + 1).is_some_and(|x| broken_value(x)) && broken.len() < 5 {
                broken.push(Price {
                    raw: format!("{code} {}", words[i + 1]),
                    currency: code.into(),
                    zero: false,
                    broken: true,
                });
            }
        }
    }
    out.extend(broken);
    out
}

const INCLUDES: &[&str] = &[
    "includes",
    "included",
    "inclusions",
    "what's included",
    "price includes",
    "inklusive",
    "im preis enthalten",
    "inclus",
    "incluye",
    "incluido",
];
const EXCLUDES: &[&str] = &[
    "excludes",
    "excluded",
    "exclusions",
    "not included",
    "nicht enthalten",
    "non inclus",
    "no incluye",
    "no incluido",
];
const BOOKING_WORDS: &[&str] = &[
    "book",
    "booking",
    "enquire",
    "enquiry",
    "inquire",
    "inquiry",
    "reserve",
    "request a quote",
    "get a quote",
    "contact",
    "buchen",
    "anfrage",
    "réserver",
    "reservar",
    "kontakt",
];

/// URL path segments of booking and contact pages (whole segments, so
/// `facebook.com` is not "book").
const BOOKING_SEGMENTS: &[&str] = &[
    "book",
    "booking",
    "bookings",
    "enquire",
    "enquiry",
    "inquire",
    "inquiry",
    "contact",
    "contact-us",
    "reserve",
    "reservation",
    "request-a-quote",
    "quote",
];

const DAY_WORDS: &[&str] = &["day", "tag", "jour", "día", "dia", "siku"];

/// Itinerary days: headings that start with "Day 1", "Tag 2" and so on, or a
/// run of "Day 1", "Day 2", ... in the visible text (itineraries often put
/// the day label outside the heading). A run needs at least two days.
fn itinerary_days(p: &Page<'_>) -> usize {
    let headings = p
        .html
        .headings
        .iter()
        .filter(|(_, h)| {
            let l = h.to_lowercase();
            DAY_WORDS.iter().any(|w| {
                l.strip_prefix(w)
                    .map(|r| r.trim_start_matches([' ', ':']))
                    .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
            })
        })
        .count();
    headings.max(text_itinerary_days(&p.lower_text()))
}

/// The longest run "day 1", "day 2", ... in lowercased text (whole words, so
/// "day 10" is not "day 1"). 0 when there are fewer than two days.
pub fn text_itinerary_days(lower: &str) -> usize {
    DAY_WORDS
        .iter()
        .map(|w| {
            (1..=60)
                .take_while(|n| contains_word(lower, &format!("{w} {n}")))
                .count()
        })
        .filter(|n| *n >= 2)
        .max()
        .unwrap_or(0)
}

fn tour_facts_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let mut c = base_check(
        cx,
        "practical_info",
        "Practical tour facts",
        Confidence::Heuristic,
    );
    let tours: Vec<&Page<'_>> = pages.iter().filter(|p| tour_like(p)).collect();
    if tours.is_empty() {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "None of the {} page(s) checked looks like a tour page, so this check does not apply.",
            pages.len()
        );
        c.suggested_action = "Nothing required.".into();
        c.evidence = json!({"pages_checked": pages.len(), "tour_pages": 0});
        return c;
    }
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut missing: BTreeMap<&'static str, Vec<&str>> = BTreeMap::new();
    let mut formatting: Vec<Value> = Vec::new();
    let mut examples: Vec<Value> = Vec::new();
    for p in &tours {
        let lower = p.lower_text();
        let heading_text: String = p
            .html
            .headings
            .iter()
            .map(|(_, h)| h.to_lowercase())
            .collect::<Vec<_>>()
            .join(" | ");
        let head = format!(
            "{} {} {}",
            p.html.title.as_deref().unwrap_or_default(),
            heading_text,
            p.html.text.chars().take(4_000).collect::<String>()
        );
        let dur = duration(&head);
        let ps = prices(&p.html.text);
        let ld_price = p
            .items()
            .find_map(|i| i.price.clone().map(|x| (x, i.currency.clone())));
        let good_prices: Vec<&Price> = ps.iter().filter(|x| !x.broken).collect();
        let includes = INCLUDES.iter().any(|w| contains_word(&lower, w));
        let excludes = EXCLUDES.iter().any(|w| contains_word(&lower, w));
        let days = itinerary_days(p);
        let (tel, mail, chat) = contact_links(p);
        let booking_link = p.html.links.iter().any(|l| {
            let t = l.text.to_lowercase();
            let h = l.href.to_lowercase();
            BOOKING_WORDS.iter().any(|w| contains_word(&t, w))
                || h.split(['/', '?', '#']).any(|seg| {
                    BOOKING_SEGMENTS
                        .iter()
                        .any(|b| seg == *b || seg.starts_with(&format!("{b}-")))
                })
        });
        let ask = p.html.form_count > 0 || tel || mail || chat || booking_link;
        let facts = [
            ("duration", dur.is_some()),
            ("price", !good_prices.is_empty() || ld_price.is_some()),
            ("inclusions", includes),
            ("exclusions", excludes),
            ("itinerary", days > 0),
            ("book_or_ask", ask),
        ];
        for (k, ok) in facts {
            if ok {
                *counts.entry(k).or_default() += 1;
            } else {
                let m = missing.entry(k).or_default();
                if m.len() < EXAMPLES {
                    m.push(p.url);
                }
            }
        }
        let mut problems: Vec<String> = ps
            .iter()
            .filter(|x| x.broken || x.zero)
            .map(|x| {
                if x.zero {
                    format!("price shown as {}", x.raw)
                } else {
                    format!("price shown as \u{201c}{}\u{201d}", x.raw)
                }
            })
            .collect();
        for token in ["{{", "}}", "[object object]"] {
            if lower.contains(token) {
                problems.push(format!("template code \u{201c}{token}\u{201d} in the text"));
            }
        }
        problems.dedup();
        if !problems.is_empty() && formatting.len() < EXAMPLES {
            formatting.push(json!({"url": p.url, "problems": problems}));
        }
        if examples.len() < EXAMPLES {
            examples.push(json!({
                "url": p.url,
                "duration": dur,
                "prices": good_prices.iter().take(3).map(|x| x.raw.clone()).collect::<Vec<_>>(),
                "json_ld_price": ld_price.map(|(pr, cur)| json!({"price": pr, "currency": cur})),
                "inclusions": includes,
                "exclusions": excludes,
                "itinerary_days": days,
                "book_or_ask": ask,
            }));
        }
    }
    let n = tours.len();
    let get = |k: &str| counts.get(k).copied().unwrap_or(0);
    c.evidence = json!({
        "pages_checked": pages.len(),
        "tour_pages": n,
        "found": counts,
        "missing_examples": missing,
        "formatting_to_review": formatting,
        "examples": examples,
        "rules": "Tour pages: JSON-LD TouristTrip or Trip, or a URL such as /tours/<name>. Duration: \"5-day\", \"5 days\", \"3 nights\". Price: a currency symbol or code next to a number, or a JSON-LD offer. Inclusions and exclusions: words such as \"Included\" and \"Not included\". Itinerary: headings such as \"Day 1\", or \"Day 1\", \"Day 2\", ... in the text. Book or ask: a form, a phone, e-mail or WhatsApp link, or a booking or contact link.",
        "not_checked": "Destinations were not checked: they cannot be told apart from other place names reliably. Prices and conditions are shown as written, never invented or corrected.",
    });
    c.summary = format!(
        "{n} tour page(s): duration on {}, a price on {}, inclusions on {}, exclusions on {}, a day-by-day itinerary on {}, a way to book or ask on {}.",
        get("duration"),
        get("price"),
        get("inclusions"),
        get("exclusions"),
        get("itinerary"),
        get("book_or_ask")
    );
    if formatting.is_empty() {
        c.status = Status::Passed;
        c.suggested_action = "No formatting problems found. Missing facts are suggestions, not requirements: where it helps travellers, state the duration, what is and is not included, and how to book on each tour page.".into();
    } else {
        c.status = Status::NeedsReview;
        c.summary.push_str(&format!(
            " {} page(s) have possible formatting problems.",
            formatting.len()
        ));
        c.suggested_action = "Open the pages listed under formatting and check the price display by hand. Nothing was changed. Missing facts elsewhere are suggestions, not requirements.".into();
    }
    c
}

// -------------------------------------------------------- 9. sources

const SOCIAL_HOSTS: &[&str] = &[
    "facebook.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "youtube.com",
    "youtu.be",
    "tiktok.com",
    "linkedin.com",
    "pinterest.com",
    "wa.me",
    "whatsapp.com",
    "t.me",
    "tripadvisor.com",
    "tripadvisor.co.uk",
    "safaribookings.com",
    "google.com",
    "goo.gl",
    "maps.app.goo.gl",
];

fn outside_content_links(p: &Page<'_>, site_hosts: &[String]) -> Vec<String> {
    let base = Url::parse(p.url).ok();
    let mut out: Vec<String> = Vec::new();
    for l in &p.html.links {
        if l.region.as_deref().is_some_and(|r| r != "main") {
            continue;
        }
        let Some(u) = base.as_ref().and_then(|b| b.join(&l.href).ok()) else {
            continue;
        };
        if !matches!(u.scheme(), "http" | "https") {
            continue;
        }
        let host = u
            .host_str()
            .unwrap_or_default()
            .trim_start_matches("www.")
            .to_lowercase();
        if site_hosts.contains(&host)
            || SOCIAL_HOSTS
                .iter()
                .any(|s| host == *s || host.ends_with(&format!(".{s}")))
        {
            continue;
        }
        let s = u.to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn site_hosts(ds: &Dataset) -> Vec<String> {
    let mut hosts: Vec<String> = ds
        .pages
        .iter()
        .filter_map(|p| Url::parse(&p.url).ok())
        .filter_map(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_lowercase())
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

fn sources_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let c = base_check(
        cx,
        "sources",
        "Links to supporting sources",
        Confidence::Heuristic,
    );
    let (v2, older) = split_v2(pages);
    if v2.is_empty() {
        return older_parser_check(c, older, "which page region each link sits in");
    }
    let mut c = c;
    let hosts = site_hosts(cx.ds);
    let articles: Vec<&&Page<'_>> = v2.iter().filter(|p| article_like(p)).collect();
    let mut citing = 0usize;
    let mut examples: Vec<Value> = Vec::new();
    let mut without: Vec<&str> = Vec::new();
    for p in &articles {
        let links = outside_content_links(p, &hosts);
        if links.is_empty() {
            if without.len() < EXAMPLES {
                without.push(p.url);
            }
        } else {
            citing += 1;
            if examples.len() < EXAMPLES {
                examples.push(json!({"url": p.url, "outside_links": links.len(), "first": links.iter().take(3).collect::<Vec<_>>()}));
            }
        }
    }
    c.evidence = json!({
        "pages_checked": v2.len(),
        "older_parser_pages": older,
        "article_like_pages": articles.len(),
        "pages_linking_out": citing,
        "examples": examples,
        "without_examples": without,
        "rules": "Article-like pages: JSON-LD Article or BlogPosting, or a URL such as /blog/<name>. Outside links: links in the main content (not navigation, header, footer or sidebar) to other websites, not counting social networks, maps and review badges.",
        "not_checked": "Linked sources were not opened. Whether they are accurate or authoritative was not checked, and more links is not better.",
    });
    if articles.is_empty() {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "No article-like pages among the {} page(s) checked, so this check does not apply.",
            v2.len()
        );
        c.suggested_action = "Nothing required.".into();
    } else if citing > 0 {
        c.status = Status::Passed;
        c.summary = format!(
            "{citing} of {} article-like page(s) link to other websites from their main content. The links were counted, not checked.",
            articles.len()
        );
        c.suggested_action = "Nothing required. Where a claim relies on official rules or figures (fees, entry rules, health advice), linking the source helps readers check it.".into();
    } else if articles.len() >= SOURCES_MIN_PAGES {
        c.status = Status::NeedsReview;
        c.summary = format!(
            "None of the {} article-like page(s) links to another website from its main content.",
            articles.len()
        );
        c.suggested_action = "A suggestion only: where a guide states fees, entry rules, health advice or other facts readers may want to verify, link the official source. Pages without such claims need no sources.".into();
    } else {
        c.status = Status::NotApplicable;
        c.summary = format!(
            "{} article-like page(s), none linking out from the main content: too few to suggest anything.",
            articles.len()
        );
        c.suggested_action = "Nothing required.".into();
    }
    c
}

// --------------------------------------------------- 7. multilingual

fn primary(code: &str) -> String {
    code.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

fn multilingual_check(cx: &Ctx<'_>, pages: &[Page<'_>]) -> Check {
    let mut c = base_check(
        cx,
        "multilingual",
        "Languages and hreflang",
        Confidence::Observed,
    );
    c.related_findings = related(cx.finding_counts, |r| {
        r.starts_with("hreflang.") || r == "html.lang_missing"
    });
    let mut langs: BTreeMap<String, usize> = BTreeMap::new();
    let mut no_lang = 0usize;
    let mut with_hreflang = 0usize;
    let mut mismatched: Vec<Value> = Vec::new();
    let mut mismatched_n = 0usize;
    let by_url: HashMap<&str, &PageInput> =
        cx.ds.pages.iter().map(|p| (p.url.as_str(), p)).collect();
    let mut targets_not_ok = 0usize;
    for p in pages {
        match &p.html.lang {
            Some(l) => *langs.entry(primary(l)).or_default() += 1,
            None => no_lang += 1,
        }
        if p.html.hreflang.is_empty() {
            continue;
        }
        with_hreflang += 1;
        let base = Url::parse(p.url).ok();
        for h in &p.html.hreflang {
            let Some(target) = base.as_ref().and_then(|b| b.join(&h.href).ok()) else {
                continue;
            };
            let t = target.as_str();
            if t == p.url || Some(t) == p.p.canonical_abs.as_deref() {
                if let Some(l) = &p.html.lang {
                    if h.lang != "x-default" && primary(&h.lang) != primary(l) {
                        mismatched_n += 1;
                        if mismatched.len() < EXAMPLES {
                            mismatched.push(
                                json!({"url": p.url, "lang": l, "hreflang_for_this_page": h.lang}),
                            );
                        }
                    }
                }
            } else if by_url
                .get(t)
                .is_some_and(|tp| tp.state != "skipped" && !tp.is_html_ok())
            {
                targets_not_ok += 1;
            }
        }
    }
    c.evidence = json!({
        "pages_checked": pages.len(),
        "languages": langs,
        "pages_without_lang": no_lang,
        "pages_with_hreflang": with_hreflang,
        "lang_differs_from_own_hreflang": mismatched_n,
        "mismatch_examples": mismatched,
        "hreflang_targets_not_readable": targets_not_ok,
        "not_checked": "Translations were not checked for accuracy. The same brand, lodge or park name across languages is normal and is not flagged.",
    });
    let languages = langs.len();
    if languages <= 1 && with_hreflang == 0 {
        if no_lang > 0 {
            c.status = Status::NeedsReview;
            c.summary = format!(
                "{no_lang} of {} page(s) declare no language with <html lang>; the site uses no hreflang.",
                pages.len()
            );
            c.suggested_action = "Declare the page language with <html lang> (see the related finding in the SEO results).".into();
        } else {
            c.status = Status::NotApplicable;
            c.summary = match langs.keys().next() {
                Some(l) => format!("The pages checked declare one language ({l}) and use no hreflang, so this check does not apply."),
                None => "No pages to check.".into(),
            };
            c.suggested_action = "Nothing required.".into();
        }
        return c;
    }
    let issues = mismatched_n + targets_not_ok + no_lang + c.related_findings.len();
    c.summary = format!(
        "{languages} language(s) declared; {with_hreflang} page(s) use hreflang. {mismatched_n} page(s) declare a language that differs from their own hreflang entry; {targets_not_ok} hreflang target(s) could not be read; {no_lang} page(s) declare no language."
    );
    if issues > 0 {
        c.status = Status::NeedsReview;
        c.suggested_action = "Fix the related hreflang findings in the SEO results, and make each page's lang match the language its own hreflang entry gives. Translations are not judged.".into();
    } else {
        c.status = Status::Passed;
        c.suggested_action = "Nothing to change.".into();
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_as_written() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd);
        assert_eq!(parse_date("2026-03-12T10:00:00+03:00"), d(2026, 3, 12));
        assert_eq!(parse_date("2026-03-12"), d(2026, 3, 12));
        assert_eq!(parse_date("12 March 2026 by Anna"), d(2026, 3, 12));
        assert_eq!(parse_date("March 12, 2026."), d(2026, 3, 12));
        assert_eq!(parse_date("12th Mar 2026"), d(2026, 3, 12));
        assert_eq!(parse_date("next week"), None);
        assert_eq!(
            text_dates("Guide. Last updated: 2 February 2026. More")[0].0,
            "modified"
        );
    }

    #[test]
    fn durations_and_prices_are_read_as_written() {
        assert_eq!(
            duration("Our 5-day Serengeti safari").as_deref(),
            Some("5-day")
        );
        assert_eq!(
            duration("Duration: 7 days / 6 nights").as_deref(),
            Some("7 days")
        );
        assert_eq!(duration("Safari ya siku 3").as_deref(), Some("siku 3"));
        assert_eq!(duration("Open 365 days a year"), None);
        let p = prices("From $1,250 per person, or USD 990 in low season. Park fees 70 USD.");
        let raw: Vec<&str> = p.iter().map(|x| x.raw.as_str()).collect();
        assert_eq!(raw, vec!["$1,250", "USD 990", "70 USD"]);
        let z = prices("Price: $0 per person");
        assert!(z[0].zero);
        let b = prices("Price: USD NaN");
        assert!(b[0].broken);
        assert_eq!(
            text_itinerary_days("1 day 1 arrive ... 2 day 2 serengeti ... day 3 crater"),
            3
        );
        assert_eq!(
            text_itinerary_days("our 10 day 10 night trip, day 1 only"),
            0
        );
    }
}
