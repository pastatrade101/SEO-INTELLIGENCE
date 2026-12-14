//! Possible empty or placeholder responses: pages that answered HTTP 200
//! with HTML that carries nothing but the site's shared template.
//!
//! A failing server sometimes answers 200 with its layout and no content
//! (an error caught by the application, an empty cache entry, a fallback
//! route). Such pages then show up as several unrelated-looking findings:
//! duplicate titles, duplicate descriptions, duplicate content and a missing
//! H1. This module recognises them with deliberately conservative rules, so
//! those findings can be grouped under one "needs review" finding while each
//! keeps its own evidence.
//!
//! # Rules
//!
//! A page is a **possible placeholder** only when every rule holds:
//!
//! 1. It answered 200 with readable HTML in this crawl and its canonical
//!    does not point to another URL (an intended duplicate).
//! 2. The crawl read at least [`MIN_READABLE_PAGES`] HTML pages, so the
//!    shared template can be told apart from page content.
//! 3. It has no H1, and every heading it has is a *template heading*: the
//!    same text (trimmed, case-folded) appears on at least
//!    [`TEMPLATE_SHARE`] of the readable HTML pages. A page with even one
//!    heading of its own is never flagged.
//! 4. Its visible text is the same as, or nearly the same as (SimHash at
//!    most [`NEAR_BITS`] bits apart), at least one other page that meets
//!    rules 1-3: the same template-only response served at different URLs.
//!    A page whose text no other page shares is never flagged, however
//!    short, so naturally short pages (a contact form, a thank-you page)
//!    stay out.
//!
//! # JavaScript
//!
//! When the raw HTML looks like a JavaScript shell
//! ([`PageInput::js_dependent`]) the raw HTML alone cannot show whether the
//! page is empty:
//!
//! * if this crawl rendered the page and the render has an H1 or a heading
//!   of its own, the page is not flagged (its content comes from
//!   JavaScript; the rendered-difference finding covers that);
//! * if the render also meets rule 3, the page is a possible placeholder
//!   with the render as extra evidence;
//! * if it was not rendered, the page is reported as
//!   [`Verdict::NeedsReviewJavaScript`]: possibly empty, possibly built by
//!   JavaScript.
//!
//! Every result is a heuristic that needs a person to look at the URL. The
//! module never says why a page was empty.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::model::{Dataset, PageInput};

/// Fewest readable HTML pages needed to tell the template apart.
pub const MIN_READABLE_PAGES: usize = 5;
/// Share of readable pages a heading must appear on to count as template.
pub const TEMPLATE_SHARE: f64 = 0.6;
/// SimHash distance (of 64 bits) at which two texts count as nearly the same.
pub const NEAR_BITS: u32 = 3;
/// Candidates compared pairwise at most (keeps very large crawls cheap).
const MAX_CANDIDATES: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Rules 1-4 hold on the raw HTML (and on the render, when one was made).
    PossiblePlaceholder,
    /// Rules 1-4 hold on the raw HTML, but the page looks like a JavaScript
    /// shell and was not rendered in this crawl.
    NeedsReviewJavaScript,
}

impl Verdict {
    pub fn key(self) -> &'static str {
        match self {
            Verdict::PossiblePlaceholder => "possible_placeholder",
            Verdict::NeedsReviewJavaScript => "needs_review_javascript",
        }
    }
}

/// One flagged page.
#[derive(Clone, Debug)]
pub struct Flagged {
    pub verdict: Verdict,
    /// Pages in the same group (same or nearly the same text), this one
    /// included. Sorted by URL.
    pub group: Vec<Uuid>,
    /// Stable group id: the smallest page id of the group.
    pub group_id: Uuid,
    /// How the page's text matched the others: `identical_text` or
    /// `nearly_identical_text`.
    pub match_kind: &'static str,
    /// The page's headings, all of them template headings.
    pub headings: Vec<String>,
    /// The render, when this crawl made one, also met rule 3.
    pub rendered_also_empty: bool,
}

/// Result of [`detect`].
#[derive(Clone, Debug, Default)]
pub struct Detection {
    pub flagged: HashMap<Uuid, Flagged>,
    /// Headings counted as template, with the share of readable pages that
    /// carry them. Empty when the crawl read too few pages.
    pub template_headings: Vec<(String, f64)>,
    pub readable_pages: usize,
}

fn norm(t: &str) -> String {
    t.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Rule 3 on one page's headings.
fn template_only(headings: &[(u8, String)], template: &HashSet<String>) -> bool {
    headings
        .iter()
        .filter(|(_, t)| !t.trim().is_empty())
        .all(|(level, t)| *level != 1 && template.contains(&norm(t)))
}

/// Applies the rules above to the crawl.
pub fn detect(ds: &Dataset) -> Detection {
    let readable: Vec<&PageInput> = ds.pages.iter().filter(|p| p.is_html_ok()).collect();
    let mut out = Detection {
        readable_pages: readable.len(),
        ..Default::default()
    };
    if readable.len() < MIN_READABLE_PAGES {
        return out;
    }
    // Template headings: on TEMPLATE_SHARE of readable pages or more.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for p in &readable {
        let h = p.html.as_ref().expect("readable pages have html");
        let mut mine: HashSet<String> = HashSet::new();
        for (_, t) in &h.headings {
            let n = norm(t);
            if !n.is_empty() {
                mine.insert(n);
            }
        }
        for n in mine {
            *seen.entry(n).or_default() += 1;
        }
    }
    let total = readable.len() as f64;
    let template: HashSet<String> = seen
        .iter()
        .filter(|(_, c)| **c as f64 / total >= TEMPLATE_SHARE)
        .map(|(t, _)| t.clone())
        .collect();
    let mut shares: Vec<(String, f64)> = seen
        .into_iter()
        .filter(|(t, _)| template.contains(t))
        .map(|(t, c)| (t, c as f64 / total))
        .collect();
    shares.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out.template_headings = shares;

    // Rules 1 and 3, on the raw HTML and, when this crawl rendered the page,
    // on the render too: a render with real headings means the raw HTML was
    // not the whole story, so the page is not flagged.
    let mut verdicts: Vec<(Verdict, bool)> = Vec::new();
    let candidates: Vec<&PageInput> = readable
        .iter()
        .copied()
        .filter(|p| !p.canonicalised_away())
        .filter(|p| template_only(&p.html.as_ref().expect("html").headings, &template))
        .filter(|p| {
            let v = match (p.rendered_html.as_ref(), p.js_dependent()) {
                (Some(r), _) if !template_only(&r.headings, &template) => return false,
                (Some(_), _) => (Verdict::PossiblePlaceholder, true),
                (None, true) => (Verdict::NeedsReviewJavaScript, false),
                (None, false) => (Verdict::PossiblePlaceholder, false),
            };
            verdicts.push(v);
            true
        })
        .take(MAX_CANDIDATES)
        .collect();
    verdicts.truncate(candidates.len());
    if candidates.len() < 2 {
        return out;
    }
    // Rule 4: union pages with the same or nearly the same text.
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    fn find(parent: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while parent[r] != r {
            r = parent[r];
        }
        let mut i = i;
        while parent[i] != r {
            let next = parent[i];
            parent[i] = r;
            i = next;
        }
        r
    }
    let mut exact = vec![false; candidates.len()];
    let mut by_hash: HashMap<&str, usize> = HashMap::new();
    for (i, p) in candidates.iter().enumerate() {
        if let Some(h) = p.content_hash.as_deref() {
            if let Some(&j) = by_hash.get(h) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
                exact[i] = true;
                exact[j] = true;
            } else {
                by_hash.insert(h, i);
            }
        }
    }
    for i in 0..candidates.len() {
        for j in (i + 1)..candidates.len() {
            if let (Some(a), Some(b)) = (candidates[i].simhash, candidates[j].simhash) {
                if (a ^ b).count_ones() <= NEAR_BITS {
                    let (x, y) = (find(&mut parent, i), find(&mut parent, j));
                    parent[x] = y;
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..candidates.len() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    for members in groups.values().filter(|m| m.len() >= 2) {
        let mut ids: Vec<&PageInput> = members.iter().map(|&i| candidates[i]).collect();
        ids.sort_by(|a, b| a.url.cmp(&b.url));
        let group: Vec<Uuid> = ids.iter().map(|p| p.page_id).collect();
        let group_id = *group.iter().min().expect("group has members");
        for &i in members {
            let p = candidates[i];
            let h = p.html.as_ref().expect("html");
            let (verdict, rendered_also_empty) = verdicts[i];
            out.flagged.insert(
                p.page_id,
                Flagged {
                    verdict,
                    group: group.clone(),
                    group_id,
                    match_kind: if exact[i] {
                        "identical_text"
                    } else {
                        "nearly_identical_text"
                    },
                    headings: h
                        .headings
                        .iter()
                        .map(|(_, t)| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect(),
                    rendered_also_empty,
                },
            );
        }
    }
    out
}
