//! Deterministic search opportunity detection from stored Search Console
//! metrics. Every comparison uses the property's own data (its own
//! click-through curve by position, its own previous period); no industry
//! averages or invented benchmarks are used. All results are heuristics:
//! they say where to look, not what Google will do.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{json, Value};

/// Summed metrics over a period. `position_sum` = Σ position × impressions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Metric {
    pub clicks: f64,
    pub impressions: f64,
    pub position_sum: f64,
}

impl Metric {
    pub fn ctr(&self) -> f64 {
        if self.impressions > 0.0 {
            self.clicks / self.impressions
        } else {
            0.0
        }
    }
    pub fn position(&self) -> Option<f64> {
        (self.impressions > 0.0).then(|| self.position_sum / self.impressions)
    }
    pub fn add(&mut self, o: &Metric) {
        self.clicks += o.clicks;
        self.impressions += o.impressions;
        self.position_sum += o.position_sum;
    }
    fn summary(&self) -> Value {
        json!({
            "clicks": self.clicks.round(),
            "impressions": self.impressions.round(),
            "ctr": round4(self.ctr()),
            "position": self.position().map(round1),
        })
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

#[derive(Debug, Clone)]
pub struct PageStat {
    pub page: String,
    pub current: Metric,
    pub previous: Metric,
}

#[derive(Debug, Clone)]
pub struct QueryPageStat {
    pub query: String,
    pub page: String,
    pub current: Metric,
    pub previous: Metric,
}

#[derive(Debug, Clone)]
pub struct DeviceStat {
    pub device: String,
    pub current: Metric,
}

#[derive(Debug, Clone)]
pub struct Input {
    pub current: (NaiveDate, NaiveDate),
    pub previous: (NaiveDate, NaiveDate),
    pub pages: Vec<PageStat>,
    pub query_pages: Vec<QueryPageStat>,
    pub devices: Vec<DeviceStat>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub kind: &'static str,
    pub fingerprint: String,
    pub page: Option<String>,
    pub query: Option<String>,
    pub title: String,
    pub recommendation: String,
    pub evidence: Value,
    pub score: f64,
}

pub const KINDS: &[(&str, &str)] = &[
    ("low_ctr", "Low click-through for its position"),
    ("near_first_page", "Close to the first page"),
    ("declining_page", "Clicks declining"),
    ("emerging_query", "Emerging search query"),
    ("cannibalization", "Several pages compete for one query"),
    ("content_refresh", "Rankings slipping"),
    ("device_gap", "Mobile click-through gap"),
];

/// Maximum suggestions of one kind per run (alert fatigue).
pub const MAX_PER_KIND: usize = 25;

// Thresholds. Below these the numbers are too small to mean anything.
const BASELINE_MIN_IMPRESSIONS: f64 = 20.0;
const BASELINE_MIN_SAMPLES: usize = 5;
const LOW_CTR_MIN_IMPRESSIONS: f64 = 100.0;
const LOW_CTR_RATIO: f64 = 0.5;
const NEAR_MIN_IMPRESSIONS: f64 = 50.0;
const DECLINE_MIN_PREV_CLICKS: f64 = 20.0;
const DECLINE_RATIO: f64 = 0.7;
const DECLINE_MIN_DROP: f64 = 10.0;
const EMERGING_MIN_IMPRESSIONS: f64 = 50.0;
const EMERGING_PREV_SHARE: f64 = 0.1;
const CANNIBAL_MIN_IMPRESSIONS: f64 = 100.0;
const CANNIBAL_MIN_SHARE: f64 = 0.2;
const REFRESH_MIN_IMPRESSIONS: f64 = 100.0;
const REFRESH_MIN_SLIP: f64 = 3.0;
const DEVICE_MIN_IMPRESSIONS: f64 = 500.0;
const DEVICE_CTR_RATIO: f64 = 0.6;

/// The property's own click-through rate by rounded position (1-20), from
/// query/page rows with enough impressions. Buckets with fewer than
/// [`BASELINE_MIN_SAMPLES`] rows are left out.
pub fn ctr_curve(rows: &[QueryPageStat]) -> BTreeMap<u32, (f64, usize)> {
    let mut acc: BTreeMap<u32, (Metric, usize)> = BTreeMap::new();
    for r in rows {
        let Some(p) = r.current.position() else {
            continue;
        };
        if r.current.impressions < BASELINE_MIN_IMPRESSIONS || p > 20.5 {
            continue;
        }
        let b = (p.round() as u32).clamp(1, 20);
        let e = acc.entry(b).or_default();
        e.0.add(&r.current);
        e.1 += 1;
    }
    acc.into_iter()
        .filter(|(_, (_, n))| *n >= BASELINE_MIN_SAMPLES)
        .map(|(b, (m, n))| (b, (m.ctr(), n)))
        .collect()
}

fn expected_ctr(curve: &BTreeMap<u32, (f64, usize)>, position: f64) -> Option<(f64, usize)> {
    curve.get(&(position.round() as u32).clamp(1, 20)).copied()
}

/// Average site CTR for positions 3-7 (what moving onto the first page
/// typically yields for this site), if the curve covers them.
fn first_page_ctr(curve: &BTreeMap<u32, (f64, usize)>) -> Option<f64> {
    let v: Vec<f64> = (3..=7).filter_map(|b| curve.get(&b).map(|x| x.0)).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn period(input: &Input) -> Value {
    json!({
        "current": {"start": input.current.0, "end": input.current.1},
        "previous": {"start": input.previous.0, "end": input.previous.1},
    })
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

pub fn detect(input: &Input) -> Vec<Candidate> {
    let curve = ctr_curve(&input.query_pages);
    let mut out = Vec::new();
    out.extend(cap(low_ctr(input, &curve)));
    out.extend(cap(near_first_page(input, &curve)));
    out.extend(cap(declining_pages(input)));
    out.extend(cap(emerging_queries(input)));
    out.extend(cap(cannibalization(input)));
    out.extend(cap(content_refresh(input)));
    out.extend(device_gap(input));
    out
}

fn cap(mut v: Vec<Candidate>) -> Vec<Candidate> {
    v.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.fingerprint.cmp(&b.fingerprint))
    });
    v.truncate(MAX_PER_KIND);
    v
}

fn qp_fingerprint(page: &str, query: &str) -> String {
    format!("{page}\n{query}")
}

fn low_ctr(input: &Input, curve: &BTreeMap<u32, (f64, usize)>) -> Vec<Candidate> {
    input
        .query_pages
        .iter()
        .filter_map(|r| {
            let pos = r.current.position()?;
            if r.current.impressions < LOW_CTR_MIN_IMPRESSIONS || pos > 10.5 {
                return None;
            }
            let (expected, samples) = expected_ctr(curve, pos)?;
            let ctr = r.current.ctr();
            if ctr >= expected * LOW_CTR_RATIO {
                return None;
            }
            let gain = r.current.impressions * (expected - ctr);
            Some(Candidate {
                kind: "low_ctr",
                fingerprint: qp_fingerprint(&r.page, &r.query),
                page: Some(r.page.clone()),
                query: Some(r.query.clone()),
                title: format!("Few clicks for “{}” despite ranking around position {:.0}", truncate(&r.query, 80), pos),
                recommendation: "Check that the page title and meta description answer this search directly and stand out in the results; \
                    also check whether rich results or other features are taking the clicks."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "current": r.current.summary(),
                    "expected_ctr": round4(expected),
                    "baseline": format!("this site's own average click-through at position {:.0}, from {samples} query/page pairs", pos.round()),
                    "score_basis": "estimated_additional_clicks",
                }),
                score: gain,
            })
        })
        .collect()
}

fn near_first_page(input: &Input, curve: &BTreeMap<u32, (f64, usize)>) -> Vec<Candidate> {
    let target = first_page_ctr(curve);
    input
        .query_pages
        .iter()
        .filter_map(|r| {
            let pos = r.current.position()?;
            if r.current.impressions < NEAR_MIN_IMPRESSIONS || !(10.5..=20.5).contains(&pos) {
                return None;
            }
            let (score, basis) = match target {
                Some(t) => ((r.current.impressions * (t - r.current.ctr())).max(0.0), "estimated_additional_clicks"),
                None => (r.current.impressions / 1000.0, "relative_weight_from_impressions"),
            };
            Some(Candidate {
                kind: "near_first_page",
                fingerprint: qp_fingerprint(&r.page, &r.query),
                page: Some(r.page.clone()),
                query: Some(r.query.clone()),
                title: format!("“{}” ranks around position {:.0}, just off the first page", truncate(&r.query, 80), pos),
                recommendation: "Strengthen this page for the query: cover the topic more completely, use the wording searchers use, \
                    and link to it from related pages with descriptive anchor text."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "current": r.current.summary(),
                    "first_page_ctr": target.map(round4),
                    "baseline": "this site's own average click-through at positions 3-7",
                    "score_basis": basis,
                }),
                score,
            })
        })
        .collect()
}

fn declining_pages(input: &Input) -> Vec<Candidate> {
    let mut by_page: HashMap<&str, Vec<&QueryPageStat>> = HashMap::new();
    for r in &input.query_pages {
        by_page.entry(r.page.as_str()).or_default().push(r);
    }
    input
        .pages
        .iter()
        .filter_map(|p| {
            let (cur, prev) = (p.current.clicks, p.previous.clicks);
            if prev < DECLINE_MIN_PREV_CLICKS || cur >= prev * DECLINE_RATIO || prev - cur < DECLINE_MIN_DROP {
                return None;
            }
            let mut lost: Vec<(&str, f64)> = by_page
                .get(p.page.as_str())
                .into_iter()
                .flatten()
                .map(|q| (q.query.as_str(), q.previous.clicks - q.current.clicks))
                .filter(|(_, d)| *d > 0.0)
                .collect();
            lost.sort_by(|a, b| b.1.total_cmp(&a.1));
            lost.truncate(5);
            Some(Candidate {
                kind: "declining_page",
                fingerprint: p.page.clone(),
                page: Some(p.page.clone()),
                query: None,
                title: format!("Clicks fell from {prev:.0} to {cur:.0} compared with the previous period"),
                recommendation: "Check whether the page changed, became slower or harder to index, or lost rankings for its main queries \
                    (the searches that lost the most clicks are listed with this suggestion)."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "current": p.current.summary(),
                    "previous": p.previous.summary(),
                    "queries_losing_clicks": lost.iter().map(|(q, d)| json!({"query": q, "clicks_lost": d.round()})).collect::<Vec<_>>(),
                    "score_basis": "clicks_lost",
                }),
                score: prev - cur,
            })
        })
        .collect()
}

fn by_query(input: &Input) -> BTreeMap<&str, Vec<&QueryPageStat>> {
    let mut m: BTreeMap<&str, Vec<&QueryPageStat>> = BTreeMap::new();
    for r in &input.query_pages {
        m.entry(r.query.as_str()).or_default().push(r);
    }
    m
}

fn emerging_queries(input: &Input) -> Vec<Candidate> {
    by_query(input)
        .into_iter()
        .filter_map(|(q, rows)| {
            let mut cur = Metric::default();
            let mut prev = Metric::default();
            for r in &rows {
                cur.add(&r.current);
                prev.add(&r.previous);
            }
            if cur.impressions < EMERGING_MIN_IMPRESSIONS || prev.impressions > cur.impressions * EMERGING_PREV_SHARE {
                return None;
            }
            let top = rows.iter().max_by(|a, b| a.current.impressions.total_cmp(&b.current.impressions))?;
            Some(Candidate {
                kind: "emerging_query",
                fingerprint: q.to_string(),
                page: Some(top.page.clone()),
                query: Some(q.to_string()),
                title: format!("New searches for “{}”", truncate(q, 80)),
                recommendation: "People have started finding the site with this search. Check that the page shown answers it well, \
                    or consider a dedicated page if the intent is different."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "current": cur.summary(),
                    "previous": prev.summary(),
                    "score_basis": "relative_weight_from_impressions",
                }),
                score: cur.impressions / 1000.0,
            })
        })
        .collect()
}

fn cannibalization(input: &Input) -> Vec<Candidate> {
    by_query(input)
        .into_iter()
        .filter_map(|(q, rows)| {
            let total: f64 = rows.iter().map(|r| r.current.impressions).sum();
            if total < CANNIBAL_MIN_IMPRESSIONS {
                return None;
            }
            let mut competing: Vec<&&QueryPageStat> =
                rows.iter().filter(|r| r.current.impressions >= total * CANNIBAL_MIN_SHARE).collect();
            if competing.len() < 2 {
                return None;
            }
            competing.sort_by(|a, b| b.current.impressions.total_cmp(&a.current.impressions));
            Some(Candidate {
                kind: "cannibalization",
                fingerprint: q.to_string(),
                page: None,
                query: Some(q.to_string()),
                title: format!("{} pages share the impressions for “{}”", competing.len(), truncate(q, 80)),
                recommendation: "Decide which page should rank for this search. Make that page the clear best answer and link to it from \
                    the others, or merge overlapping pages. This can be intended (for example a category and a product page)."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "total_impressions": total.round(),
                    "pages": competing.iter().map(|r| json!({
                        "page": r.page,
                        "share_of_impressions": round4(r.current.impressions / total),
                        "metrics": r.current.summary(),
                    })).collect::<Vec<_>>(),
                    "score_basis": "relative_weight_from_impressions",
                }),
                score: total / 1000.0,
            })
        })
        .collect()
}

fn content_refresh(input: &Input) -> Vec<Candidate> {
    input
        .pages
        .iter()
        .filter_map(|p| {
            let (cur, prev) = (p.current.position()?, p.previous.position()?);
            if prev > 20.0 || cur < prev + REFRESH_MIN_SLIP || p.current.impressions < REFRESH_MIN_IMPRESSIONS {
                return None;
            }
            Some(Candidate {
                kind: "content_refresh",
                fingerprint: p.page.clone(),
                page: Some(p.page.clone()),
                query: None,
                title: format!("Average position slipped from {prev:.1} to {cur:.1}"),
                recommendation: "Review the page against what currently ranks: update outdated facts, dates and prices, \
                    fill gaps in the topic, and check for technical issues reported on this page."
                    .into(),
                evidence: json!({
                    "period": period(input),
                    "current": p.current.summary(),
                    "previous": p.previous.summary(),
                    "score_basis": "relative_weight_from_impressions",
                }),
                score: p.current.impressions / 1000.0 * (cur - prev) / 3.0,
            })
        })
        .collect()
}

fn device_gap(input: &Input) -> Option<Candidate> {
    let find = |d: &str| {
        input
            .devices
            .iter()
            .find(|x| x.device.eq_ignore_ascii_case(d))
            .map(|x| x.current)
    };
    let (m, d) = (find("MOBILE")?, find("DESKTOP")?);
    if m.impressions < DEVICE_MIN_IMPRESSIONS || d.impressions < DEVICE_MIN_IMPRESSIONS {
        return None;
    }
    let (mp, dp) = (m.position()?, d.position()?);
    if (mp - dp).abs() > 2.0 || m.ctr() >= d.ctr() * DEVICE_CTR_RATIO {
        return None;
    }
    Some(Candidate {
        kind: "device_gap",
        fingerprint: "MOBILE".into(),
        page: None,
        query: None,
        title: format!(
            "Mobile click-through ({:.1}%) is well below desktop ({:.1}%) at similar positions",
            m.ctr() * 100.0,
            d.ctr() * 100.0
        ),
        recommendation: "Check how titles and snippets appear on mobile (truncation), mobile page speed and usability, \
            and whether mobile results show features that take clicks."
            .into(),
        evidence: json!({
            "period": period(input),
            "mobile": m.summary(),
            "desktop": d.summary(),
            "score_basis": "estimated_additional_clicks_upper_bound",
        }),
        score: m.impressions * (d.ctr() - m.ctr()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn m(clicks: f64, impressions: f64, position: f64) -> Metric {
        Metric {
            clicks,
            impressions,
            position_sum: position * impressions,
        }
    }
    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn qp(q: &str, p: &str, cur: Metric, prev: Metric) -> QueryPageStat {
        QueryPageStat {
            query: q.into(),
            page: p.into(),
            current: cur,
            previous: prev,
        }
    }
    fn input(
        query_pages: Vec<QueryPageStat>,
        pages: Vec<PageStat>,
        devices: Vec<DeviceStat>,
    ) -> Input {
        Input {
            current: (d("2026-11-01"), d("2026-11-28")),
            previous: (d("2026-10-04"), d("2026-10-31")),
            pages,
            query_pages,
            devices,
        }
    }

    /// Five ordinary pairs at position 3 with 10% CTR form the baseline.
    fn baseline() -> Vec<QueryPageStat> {
        (0..5)
            .map(|i| {
                qp(
                    &format!("base {i}"),
                    &format!("/b{i}"),
                    m(10.0, 100.0, 3.0),
                    m(10.0, 100.0, 3.0),
                )
            })
            .collect()
    }

    #[test]
    fn low_ctr_uses_own_curve_and_needs_a_baseline() {
        let mut rows = baseline();
        rows.push(qp(
            "safari prices",
            "/prices",
            m(5.0, 500.0, 3.2),
            Metric::default(),
        ));
        let found = detect(&input(rows.clone(), vec![], vec![]));
        let c = found.iter().find(|c| c.kind == "low_ctr").unwrap();
        assert_eq!(c.query.as_deref(), Some("safari prices"));
        // Baseline at position 3 includes the row itself: (50+5)/(500+500)=0.055.
        assert!((c.evidence["expected_ctr"].as_f64().unwrap() - 0.055).abs() < 1e-9);
        assert!((c.score - 500.0 * (0.055 - 0.01)).abs() < 1e-6);

        // Without five comparable rows there is no baseline and no claim.
        let few = vec![qp(
            "safari prices",
            "/prices",
            m(5.0, 500.0, 3.2),
            Metric::default(),
        )];
        assert!(detect(&input(few, vec![], vec![]))
            .iter()
            .all(|c| c.kind != "low_ctr"));
    }

    #[test]
    fn near_first_page_and_cannibalization() {
        let mut rows = baseline();
        rows.push(qp(
            "zanzibar tour",
            "/zanzibar",
            m(1.0, 200.0, 13.0),
            Metric::default(),
        ));
        rows.push(qp(
            "kilimanjaro",
            "/kili",
            m(5.0, 120.0, 6.0),
            Metric::default(),
        ));
        rows.push(qp(
            "kilimanjaro",
            "/kili-routes",
            m(2.0, 80.0, 9.0),
            Metric::default(),
        ));
        let found = detect(&input(rows, vec![], vec![]));
        let near = found.iter().find(|c| c.kind == "near_first_page").unwrap();
        assert_eq!(near.query.as_deref(), Some("zanzibar tour"));
        assert_eq!(near.evidence["score_basis"], "estimated_additional_clicks");
        let can = found.iter().find(|c| c.kind == "cannibalization").unwrap();
        assert_eq!(can.fingerprint, "kilimanjaro");
        assert_eq!(can.evidence["pages"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn declines_emerging_refresh_and_device_gap() {
        let rows = vec![
            qp(
                "serengeti",
                "/serengeti",
                m(10.0, 400.0, 4.0),
                m(40.0, 400.0, 3.0),
            ),
            qp(
                "new route",
                "/serengeti",
                m(2.0, 80.0, 8.0),
                Metric::default(),
            ),
        ];
        let pages = vec![
            PageStat {
                page: "/serengeti".into(),
                current: m(12.0, 480.0, 7.0),
                previous: m(40.0, 400.0, 3.0),
            },
            PageStat {
                page: "/stable".into(),
                current: m(30.0, 300.0, 3.0),
                previous: m(31.0, 300.0, 3.0),
            },
        ];
        let devices = vec![
            DeviceStat {
                device: "MOBILE".into(),
                current: m(10.0, 1000.0, 5.0),
            },
            DeviceStat {
                device: "DESKTOP".into(),
                current: m(50.0, 1000.0, 4.5),
            },
        ];
        let found = detect(&input(rows, pages, devices));
        let kinds: Vec<_> = found
            .iter()
            .map(|c| (c.kind, c.fingerprint.as_str()))
            .collect();
        assert!(kinds.contains(&("declining_page", "/serengeti")));
        assert!(!kinds.contains(&("declining_page", "/stable")));
        assert!(kinds.contains(&("emerging_query", "new route")));
        assert!(kinds.contains(&("content_refresh", "/serengeti")));
        assert!(kinds.contains(&("device_gap", "MOBILE")));
        let decl = found.iter().find(|c| c.kind == "declining_page").unwrap();
        assert_eq!(
            decl.evidence["queries_losing_clicks"][0]["query"],
            "serengeti"
        );
        assert_eq!(decl.score, 28.0);
    }

    #[test]
    fn small_numbers_produce_nothing() {
        let rows = vec![qp("rare", "/x", m(0.0, 15.0, 12.0), m(3.0, 10.0, 5.0))];
        let pages = vec![PageStat {
            page: "/x".into(),
            current: m(0.0, 15.0, 12.0),
            previous: m(3.0, 10.0, 5.0),
        }];
        assert!(detect(&input(rows, pages, vec![])).is_empty());
    }

    #[test]
    fn caps_each_kind() {
        let rows: Vec<_> = (0..40)
            .map(|i| {
                qp(
                    &format!("q{i}"),
                    "/p",
                    m(0.0, 100.0 + f64::from(i), 15.0),
                    Metric::default(),
                )
            })
            .collect();
        let found = detect(&input(rows, vec![], vec![]));
        assert_eq!(
            found.iter().filter(|c| c.kind == "near_first_page").count(),
            MAX_PER_KIND
        );
        assert_eq!(
            found.iter().filter(|c| c.kind == "emerging_query").count(),
            MAX_PER_KIND
        );
        // Highest impressions first.
        assert_eq!(
            found
                .iter()
                .find(|c| c.kind == "near_first_page")
                .unwrap()
                .query
                .as_deref(),
            Some("q39")
        );
    }
}
