//! Contextual internal link suggestions, deterministic.
//!
//! A target page contributes a key phrase (its H1, or its title without the
//! brand suffix). A source page qualifies when its visible text already
//! contains that exact phrase (whole words), it does not link to the
//! target yet, and both pages are indexable. The suggestion is to turn the
//! existing phrase into a link: no text is invented and nothing is inserted
//! where the topic is not already mentioned. Under-linked targets score
//! higher. Topic and industry models are later work.

use std::collections::{HashMap, HashSet};

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde_json::json;
use uuid::Uuid;

use crate::graph::Graph;
use crate::model::{Dataset, Opportunity, PageInput};

pub const MAX_PER_TARGET: usize = 5;
pub const MAX_TOTAL: usize = 500;
const MIN_WORDS: usize = 2;
const MAX_WORDS: usize = 6;

const GENERIC: &[&str] = &[
    "home",
    "home page",
    "contact",
    "contact us",
    "about",
    "about us",
    "blog",
    "news",
    "login",
    "log in",
    "sign in",
    "sign up",
    "register",
    "cart",
    "checkout",
    "search",
    "search results",
    "privacy policy",
    "terms and conditions",
    "terms of service",
    "cookie policy",
    "page not found",
    "read more",
    "learn more",
    "click here",
    "our services",
    "our team",
    "welcome",
];

/// The phrase a page is "about", lowercase, or None if unusable.
pub fn key_phrase(p: &PageInput) -> Option<String> {
    let h = p.html.as_ref()?;
    let raw = h
        .h1s()
        .find(|t| !t.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            h.title.as_deref().map(|t| {
                // Drop a brand suffix: "Safari tours | Acme" -> "Safari tours".
                t.split(['|', '–', '—', '·'])
                    .next()
                    .unwrap_or(t)
                    .split(" - ")
                    .next()
                    .unwrap_or(t)
                    .to_string()
            })
        })?;
    let phrase = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    let words = phrase.split_whitespace().count();
    if !(MIN_WORDS..=MAX_WORDS).contains(&words)
        || phrase.chars().count() < 8
        || GENERIC.contains(&phrase.as_str())
    {
        return None;
    }
    Some(phrase)
}

fn is_word_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.map(char::is_alphanumeric).unwrap_or(false)
        && !after.map(char::is_alphanumeric).unwrap_or(false)
}

/// The sentence (or a window of up to ~240 characters) around a match.
fn context(text: &str, start: usize, end: usize) -> String {
    let mut s = text[..start]
        .rfind(['.', '!', '?', '\n'])
        .map(|i| i + 1)
        .unwrap_or(0);
    let mut e = text[end..]
        .find(['.', '!', '?', '\n'])
        .map(|i| end + i + 1)
        .unwrap_or(text.len());
    if start - s > 120 {
        s = start - 120;
    }
    if e - end > 120 {
        e = end + 120;
    }
    while !text.is_char_boundary(s) {
        s -= 1;
    }
    while !text.is_char_boundary(e) {
        e += 1;
    }
    text[s..e].trim().to_string()
}

pub fn find(ds: &Dataset, graph: &Graph) -> Vec<Opportunity> {
    let indexable: Vec<&PageInput> = ds.pages.iter().filter(|p| p.indexable()).collect();
    let targets: Vec<(&PageInput, String)> = indexable
        .iter()
        .filter(|p| p.depth > 0)
        .filter_map(|p| key_phrase(p).map(|k| (*p, k)))
        .collect();
    if targets.is_empty() {
        return vec![];
    }
    // Same phrase on several targets is ambiguous: skip those phrases.
    let mut phrase_count: HashMap<&str, usize> = HashMap::new();
    for (_, k) in &targets {
        *phrase_count.entry(k.as_str()).or_default() += 1;
    }
    let targets: Vec<(&PageInput, String)> = targets
        .iter()
        .filter(|(_, k)| phrase_count[k.as_str()] == 1)
        .cloned()
        .collect();
    let patterns: Vec<&str> = targets.iter().map(|(_, k)| k.as_str()).collect();
    let Ok(ac): Result<AhoCorasick, _> = AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .match_kind(MatchKind::Standard)
        .build(&patterns)
    else {
        return vec![];
    };

    let mut existing: HashSet<(Uuid, Uuid)> = HashSet::new();
    for l in &ds.links {
        if let Some(t) = l.to_page {
            existing.insert((l.from, t));
        }
    }
    let max_pr = graph
        .pagerank
        .iter()
        .cloned()
        .fold(0.0, f64::max)
        .max(f64::MIN_POSITIVE);

    let mut per_target: HashMap<usize, Vec<Opportunity>> = HashMap::new();
    for src in &indexable {
        let Some(text) = src
            .html
            .as_ref()
            .map(|h| h.text.as_str())
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let lower = text.to_lowercase();
        // Lowercasing can change byte offsets for some scripts; match on the
        // lowercase text and take context from it too.
        let mut seen_here: HashSet<usize> = HashSet::new();
        for m in ac.find_overlapping_iter(&lower) {
            let ti = m.pattern().as_usize();
            if seen_here.contains(&ti) || !is_word_boundary(&lower, m.start(), m.end()) {
                continue;
            }
            let (target, phrase) = &targets[ti];
            if target.page_id == src.page_id || existing.contains(&(src.page_id, target.page_id)) {
                continue;
            }
            seen_here.insert(ti);
            let t_in = graph.inlinks_of(target.page_id).unwrap_or(0);
            let s_pr = graph.pagerank_of(src.page_id).unwrap_or(0.0) / max_pr;
            let words = phrase.split_whitespace().count() as f64;
            let score =
                0.6 / (1.0 + f64::from(t_in)) + 0.2 * (words / MAX_WORDS as f64) + 0.2 * s_pr;
            per_target.entry(ti).or_default().push(Opportunity {
                source_page_id: src.page_id,
                target_page_id: target.page_id,
                source_url: src.url.clone(),
                target_url: target.url.clone(),
                anchor_text: lower[m.start()..m.end()].to_string(),
                context: context(&lower, m.start(), m.end()),
                score: score as f32,
                reason: json!({
                    "matched_phrase": phrase,
                    "phrase_source": "target H1 or title",
                    "target_internal_inlinks": t_in,
                    "source_importance": (s_pr * 1000.0).round() / 1000.0,
                }),
            });
        }
    }
    let mut out: Vec<Opportunity> = Vec::new();
    for (_, mut list) in per_target {
        list.sort_by(|a, b| b.score.total_cmp(&a.score));
        list.truncate(MAX_PER_TARGET);
        out.extend(list);
    }
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.source_url.cmp(&b.source_url))
    });
    out.truncate(MAX_TOTAL);
    out
}
