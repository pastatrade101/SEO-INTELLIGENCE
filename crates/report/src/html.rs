//! Self-contained, printable HTML. Crawled text (titles, URLs) is untrusted:
//! everything is escaped, links are emitted only for http(s) URLs, and the
//! page has no scripts. Serve it with a restrictive CSP (see the API route).

use std::fmt::Write as _;

use crate::{SeverityTotals, SiteReport};

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// A link for http(s) URLs, plain escaped text otherwise.
fn link(url: &str) -> String {
    let lower = url.trim_start().to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        format!(
            "<a href=\"{}\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">{}</a>",
            escape(url),
            escape(url)
        )
    } else {
        escape(url)
    }
}

fn badge(sev: &str) -> String {
    let class = match sev {
        "critical" | "high" | "medium" | "low" | "info" => sev,
        _ => "info",
    };
    format!("<span class=\"sev {class}\">{}</span>", escape(sev))
}

fn sev_text(t: &SeverityTotals) -> String {
    format!(
        "{} critical, {} high, {} medium, {} low, {} info",
        t.critical, t.high, t.medium, t.low, t.info
    )
}

fn sev_row(t: &SeverityTotals) -> String {
    format!(
        "<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><b>{}</b></td>",
        t.critical,
        t.high,
        t.medium,
        t.low,
        t.info,
        t.total()
    )
}

const STYLE: &str = "body{font:15px/1.5 system-ui,-apple-system,Segoe UI,Roboto,sans-serif;color:#1d2433;max-width:1040px;margin:0 auto;padding:32px 24px}\
h1{font-size:26px;margin:0 0 4px}h2{font-size:19px;margin:36px 0 10px;padding-bottom:6px;border-bottom:2px solid #e6e9ef}\
h3{font-size:16px;margin:22px 0 8px}.muted{color:#5d6678}.small{font-size:13px}\
table{border-collapse:collapse;width:100%;margin:8px 0 16px}th,td{text-align:left;padding:6px 8px;border-bottom:1px solid #e6e9ef;vertical-align:top}\
th{background:#f5f7fa;font-weight:600}td.n,th.n{text-align:right}\
.cards{display:flex;flex-wrap:wrap;gap:12px;margin:16px 0}.card{flex:1 1 150px;border:1px solid #e6e9ef;border-radius:8px;padding:12px}\
.card .v{font-size:24px;font-weight:700}.card .l{font-size:13px;color:#5d6678}\
.headline{background:#f5f7fa;border-left:4px solid #3b5bdb;padding:12px 16px;border-radius:4px}\
.sev{display:inline-block;padding:1px 8px;border-radius:10px;font-size:12px;font-weight:600;color:#fff}\
.critical{background:#c92a2a}.high{background:#e8590c}.medium{background:#f59f00;color:#1d2433}.low{background:#4c6ef5}.info{background:#868e96}\
.bar{background:#e6e9ef;border-radius:3px;height:10px;width:160px;display:inline-block;vertical-align:middle}\
.bar span{display:block;height:10px;border-radius:3px;background:#3b5bdb}\
.rec{margin:4px 0 0}.box{border:1px solid #e6e9ef;border-radius:8px;padding:12px 16px;margin:10px 0}\
a{color:#3b5bdb;word-break:break-all}ul{padding-left:20px}\
.facts td:first-child{color:#5d6678;width:34%}.note{background:#fff8e6;border-left:4px solid #f59f00;padding:10px 14px;border-radius:4px}\
.health{border:1px solid #e6e9ef;border-left:5px solid var(--band);border-radius:8px;padding:14px 18px;margin:16px 0}\
.health .k{font-size:12px;font-weight:700;letter-spacing:.06em;color:#5d6678}.health .s{font-size:40px;font-weight:700;color:var(--band);line-height:1.1}\
.health .s small{font-size:16px;color:#5d6678}.band{display:inline-block;margin-left:10px;padding:2px 10px;border-radius:10px;font-size:13px;font-weight:700;color:var(--band);background:var(--band-bg);vertical-align:middle}\
.b-strong{--band:#0d5c3f;--band-bg:#e2f2ea}.b-improve{--band:#8a5a00;--band-bg:#fbf1d3}.b-attention{--band:#a4210f;--band-bg:#fbe9e6}.b-none{--band:#4a5561;--band-bg:#eceef0}\
ol.fixes>li{margin:0 0 10px}\
@page{size:A4;margin:0}\
@media print{body{max-width:none;padding:0}main{padding:16mm 14mm;box-decoration-break:clone;-webkit-box-decoration-break:clone}\
a{color:#1d2433;text-decoration:none;overflow-wrap:anywhere}h2,h3{break-after:avoid}.box,tr,.card,li{break-inside:avoid}.cards{break-inside:avoid}}";

/// The Technical SEO Health box: score, written band, pages and crawl status
/// with its limitation, main factors, method and disclaimer.
fn health(h: &mut String, x: &crate::health::Health) {
    use crate::health::Band;
    let class = match x.band {
        Some(Band::StrongFoundation) => "b-strong",
        Some(Band::NeedsImprovement) => "b-improve",
        Some(Band::NeedsAttention) => "b-attention",
        None => "b-none",
    };
    let score = x.score.map_or_else(
        || "No score".to_string(),
        |s| format!("{s}<small>/100</small>"),
    );
    let _ = write!(
        h,
        "<section class=\"health {class}\" aria-label=\"Technical SEO Health\"><div class=\"k\">TECHNICAL SEO HEALTH</div>\
         <p><span class=\"s\">{score}</span><span class=\"band\">{}</span></p>\
         <p><strong>{} pages checked · {}</strong><br><span class=\"muted small\">{}</span></p>",
        escape(&x.label),
        x.pages_checked,
        escape(&x.crawl_status_label),
        escape(&x.crawl_note)
    );
    if !x.factors.is_empty() {
        h.push_str("<p class=\"small\"><strong>Main factors that lowered the score</strong></p><ol class=\"small\">");
        for f in x.factors.iter().take(3) {
            let _ = write!(
                h,
                "<li>{} <span class=\"muted\">– {}, {:.1} points, {} in this check</span></li>",
                escape(&f.title),
                escape(&f.area_label),
                f.points,
                f.observed
            );
        }
        h.push_str("</ol>");
    }
    if let Some(c) = &x.ceiling {
        let _ = write!(
            h,
            "<p class=\"small\"><strong>Capped at {}:</strong> {}</p>",
            c.max,
            escape(&c.reason)
        );
    }
    h.push_str(
        "<p class=\"small\"><strong>How this score works</strong></p><ul class=\"small muted\">",
    );
    for line in &x.method {
        let _ = write!(h, "<li>{}</li>", escape(line));
    }
    h.push_str("</ul>");
    let _ = write!(
        h,
        "<p class=\"muted small\">{}</p></section>",
        escape(&x.disclaimer)
    );
}

/// Partial-crawl reason with the re-run tip, then counts a partial crawl
/// inflates.
fn caveats(h: &mut String, r: &SiteReport) {
    if r.basis.crawl.is_some() && !r.basis.complete {
        let text = r.insights.rerun.as_ref().map_or(
            "This was a partial crawl. Some pages were not checked, so some issues may be missing \
             and site-wide findings were not marked fixed. See Coverage and limitations.",
            |x| x.text.as_str(),
        );
        let _ = write!(
            h,
            "<p class=\"note small\"><strong>Partial crawl.</strong> {}</p>",
            escape(text)
        );
    }
    for c in &r.insights.caveats {
        let _ = write!(
            h,
            "<div class=\"box small\"><strong>Read with care: {}</strong><br>{}</div>",
            escape(&c.title),
            escape(&c.text)
        );
    }
}

/// Practical fixes from the measurements, biggest first.
fn fixes(h: &mut String, r: &SiteReport) {
    let i = &r.insights;
    if i.fixes.is_empty() && i.tool_speed.is_none() {
        return;
    }
    h.push_str("<h2>Speed and crawling, biggest first</h2>");
    if !i.fixes.is_empty() {
        h.push_str("<p class=\"muted small\">Worked out from this check's measurements.</p><ol class=\"fixes\">");
        for f in &i.fixes {
            let _ = write!(
                h,
                "<li><strong>{}</strong><br>{}</li>",
                escape(&f.title),
                escape(&f.text)
            );
        }
        h.push_str("</ol>");
    }
    if let Some(t) = &i.tool_speed {
        let _ = write!(
            h,
            "<p class=\"muted small\"><strong>This check's own speed:</strong> {}</p>",
            escape(t)
        );
    }
}

pub fn render(r: &SiteReport) -> String {
    let mut h = String::with_capacity(64 * 1024);
    let _ = write!(
        h,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex,nofollow\">\
         <title>SEO report: {}</title><style>{STYLE}</style></head><body><main>",
        escape(&r.website.primary_domain)
    );
    let z = &r.timezone;
    let _ = write!(
        h,
        "<h1>Technical SEO report: {}</h1><p class=\"muted\">{} · generated {}</p>",
        escape(&r.website.name),
        escape(&r.website.primary_domain),
        escape(&z.format(r.generated_at))
    );
    if let Some(c) = &r.basis.crawl {
        h.push_str("<table class=\"facts small\">");
        let _ = write!(
            h,
            "<tr><td>Start URL</td><td>{}</td></tr>",
            link(&c.start_url)
        );
        if let Some(f) = c.finished_at {
            let _ = write!(
                h,
                "<tr><td>Crawl finished</td><td>{}</td></tr>",
                escape(&z.format(f))
            );
        }
        if let Some(d) = c.duration_seconds {
            let _ = write!(h, "<tr><td>Crawl duration</td><td>{d} s</td></tr>");
        }
        let _ = write!(
            h,
            "<tr><td>Method</td><td>{}</td></tr></table>",
            escape(&r.method_summary())
        );
    }
    let _ = write!(
        h,
        "<p class=\"headline\">{}</p>",
        escape(&r.summary.headline)
    );
    health(&mut h, &r.health);

    // Key figures
    let s = &r.summary;
    let _ = write!(
        h,
        "<div class=\"cards\">\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">pages checked (URLs that answered in this crawl)</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">pages with serious issues (critical or high)</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">pages with an issue observed in this crawl</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">open findings across {} kinds of issue</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">open incidents</div></div></div>\
         <p class=\"muted small\">Open findings by severity: {}. A page can have several findings, so findings and pages \
         are counted separately and never added together.</p>",
        s.pages_checked,
        s.pages_with_serious_issues,
        s.pages_with_any_issue,
        s.open_findings.total(),
        s.issue_groups,
        s.active_incidents,
        sev_text(&s.open_findings)
    );
    let _ = write!(h, "<p class=\"muted small\">Open occurrences: {} observed in the latest crawl; {} remain open but were not rechecked.</p>", r.all_issue_groups.iter().map(|i| i.observed_latest).sum::<i64>(), r.all_issue_groups.iter().map(|i| i.not_rechecked).sum::<i64>());
    if s.baseline && r.basis.crawl.is_some() {
        h.push_str(
            "<p class=\"muted small\">This first analysed crawl is the baseline. Later crawls can show changes for pages that are rechecked.</p>",
        );
    }
    caveats(&mut h, r);

    // Action plan
    if r.basis.crawl.is_some() {
        h.push_str("<h2>Fix these first</h2>");
        if r.all_issue_groups.is_empty() {
            h.push_str("<p>No open issues were found in the latest analysed crawl.</p>");
        } else {
            let _ = write!(
                h,
                "<p class=\"muted small\">{}</p><p class=\"muted small\">{}</p>",
                escape(crate::PRIORITY_ORDER),
                escape(crate::CONFIDENCE_NOTE)
            );
            if let Some(u) = &r.details_url {
                let _ = write!(
                    h,
                    "<p class=\"small\"><b>Every affected URL, with full evidence:</b> {}</p>",
                    link(u)
                );
            }
            let shown = r.all_issue_groups.len().min(crate::TOP_ACTIONS);
            for (n, i) in r.all_issue_groups.iter().take(shown).enumerate() {
                let _ = write!(
                    h,
                    "<div class=\"box\"><b>{}. {}</b> {} <span class=\"muted small\">{} · confidence: {} · {} · {} · effort {}{}</span>\
                     <p class=\"rec\"><b>What to do:</b> {}</p><p class=\"rec muted small\"><b>Why it matters:</b> {}</p>",
                    n + 1,
                    escape(&i.title),
                    badge(&i.severity),
                    escape(&i.priority_label),
                    crate::confidence_label(i.confidence),
                    escape(&crate::scope_text(i)),
                    escape(&i.classification.replace('_', " ")),
                    escape(&i.effort),
                    if i.regressions > 0 {
                        format!(" · came back {} time(s)", i.regressions)
                    } else {
                        String::new()
                    },
                    escape(&i.recommendation),
                    escape(&i.impact)
                );
                if let Some(t) = crate::root_cause_text(i) {
                    let _ = write!(
                        h,
                        "<p class=\"rec small\"><b>Shared root cause:</b> {}</p>",
                        escape(&t)
                    );
                }
                let _ = write!(
                    h,
                    "<p class=\"rec muted small\"><b>Why this position:</b> {}</p>",
                    escape(&i.priority_reason)
                );
                if !i.example_urls.is_empty() {
                    let shown = i.example_urls.len().min(3);
                    let _ = write!(
                        h,
                        "<p class=\"rec small\">Examples ({} of {}):</p><ul class=\"small\">",
                        shown,
                        i.affected.max(shown as i64)
                    );
                    for u in i.example_urls.iter().take(shown) {
                        let ev: Vec<String> = crate::evidence_for(i, u)
                            .iter()
                            .map(|l| escape(l))
                            .collect();
                        let _ = write!(h, "<li>{}", link(u));
                        if !ev.is_empty() {
                            let _ =
                                write!(h, "<br><span class=\"muted\">{}</span>", ev.join("<br>"));
                        }
                        h.push_str("</li>");
                    }
                    h.push_str("</ul>");
                }
                h.push_str("</div>");
            }
            if r.all_issue_groups.len() > shown {
                let _ = write!(
                    h,
                    "<p class=\"muted small\">Showing the top {shown} of {} kinds of issue. All of them are listed in \
                     \"All open issues\" at the end; ask the report provider for any additional stored details.</p>",
                    r.all_issue_groups.len()
                );
            }
        }
    }
    if !r.quick_wins.is_empty() {
        h.push_str(
            "<h2>Quick wins</h2><p class=\"muted small\">Low-effort fixes. Listed separately; they are not ranked above outages.</p><ul>",
        );
        for i in &r.quick_wins {
            let _ = write!(
                h,
                "<li>{} <b>{}</b>: {} ({})</li>",
                badge(&i.severity),
                escape(&i.title),
                escape(&i.recommendation),
                escape(&crate::scope_text(i))
            );
        }
        h.push_str("</ul>");
    }
    fixes(&mut h, r);

    if !r.tool_configuration.is_empty() {
        h.push_str(
            "<h2>Settings to change for the next crawl</h2><p class=\"muted small\">These are settings of this tool, not fixes to the website.</p><ul>",
        );
        for t in &r.tool_configuration {
            let _ = write!(h, "<li>{}</li>", escape(t));
        }
        h.push_str("</ul>");
    }

    // Changes
    if r.basis.crawl.is_some() && s.baseline {
        h.push_str(
            "<h2>Changes since the previous crawl</h2><p>There is no earlier crawl to compare with. This crawl is the baseline.</p>",
        );
    } else if !r.changes.is_empty() {
        let c = &r.summary.changes_since_previous_crawl;
        let _ = write!(
            h,
            "<h2>Changes since the previous crawl</h2><p>{} new · {} fixed (no longer seen when rechecked) · {} came back.</p>\
             <p class=\"muted small\">{}</p><table><tr><th>Change</th><th>Severity</th><th>Issue</th><th>URL</th></tr>",
            c.opened,
            c.resolved,
            c.regressed,
            escape(&crate::changes_note(c, r.changes.len(), r.details_url.is_some()))
        );
        for ch in &r.changes {
            let label = match ch.kind.as_str() {
                "opened" => "new",
                "resolved" => "no longer seen",
                "regressed" => "came back",
                k => k,
            };
            let _ = write!(
                h,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(label),
                badge(&ch.severity),
                escape(&ch.title),
                ch.url
                    .as_deref()
                    .map(link)
                    .unwrap_or_else(|| "site-wide".into())
            );
        }
        h.push_str("</table>");
    }

    // What the crawler did, and what the report rests on
    if let Some(a) = &r.basis.crawl_activity {
        h.push_str("<h2>What the crawler did</h2><table class=\"facts\">");
        for (l, v) in a.rows() {
            let _ = write!(h, "<tr><td>{}</td><td>{}</td></tr>", escape(l), escape(&v));
        }
        h.push_str("</table>");
    }
    let _ = write!(
        h,
        "<h2>Coverage and limitations</h2><p>{}</p>",
        escape(&r.statement_in_zone())
    );
    if !r.basis.limitations.is_empty() {
        h.push_str("<ul class=\"small\">");
        for l in &r.basis.limitations {
            let _ = write!(h, "<li>{}</li>", escape(l));
        }
        h.push_str("</ul>");
    }

    // Findings by category
    h.push_str("<h2>Open issues by area</h2>");
    if r.findings.by_category.is_empty() {
        h.push_str("<p>No open issues.</p>");
    } else {
        h.push_str(
            "<table><tr><th>Area</th><th class=\"n\">Critical</th><th class=\"n\">High</th><th class=\"n\">Medium</th>\
             <th class=\"n\">Low</th><th class=\"n\">Info</th><th class=\"n\">Total</th></tr>",
        );
        for c in &r.findings.by_category {
            let _ = write!(
                h,
                "<tr><td>{}</td>{}</tr>",
                escape(&c.label),
                sev_row(&c.open).replace("<td>", "<td class=\"n\">")
            );
        }
        let _ = write!(
            h,
            "<tr><th>All</th>{}</tr></table>",
            sev_row(&r.findings.open_by_severity).replace("<td>", "<td class=\"n\">")
        );
        for c in &r.findings.by_category {
            let _ = write!(h, "<h3>{}</h3><table><tr><th>Issue</th><th>Severity</th><th>Type</th><th class=\"n\">Affected</th></tr>", escape(&c.label));
            for rule in &c.rules {
                let _ = write!(
                    h,
                    "<tr><td>{}<br><span class=\"muted small\">{}</span></td><td>{}</td><td>{}</td><td class=\"n\">{}</td></tr>",
                    escape(&rule.title),
                    escape(&rule.rule_id),
                    badge(&rule.severity),
                    escape(&rule.classification.replace('_', " ")),
                    rule.affected
                );
            }
            h.push_str("</table>");
        }
    }

    // Pages needing attention
    if !r.worst_pages.is_empty() {
        h.push_str(
            "<h2>Pages that need the most attention</h2><table><tr><th>URL</th><th class=\"n\">Open</th>\
             <th class=\"n\">Critical</th><th class=\"n\">High</th></tr>",
        );
        for p in &r.worst_pages {
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
                link(&p.url),
                p.open_findings,
                p.critical,
                p.high
            );
        }
        h.push_str("</table>");
    }

    // Coverage
    if let Some(cov) = &r.coverage {
        h.push_str("<h2>Crawl coverage</h2>");
        if let Some(c) = &r.basis.crawl {
            let _ = write!(
                h,
                "<p class=\"small muted\">{} discovered · {} fetched · {} failed · {} skipped · {} unchanged since last crawl · {} changed{}</p>",
                c.pages_discovered,
                c.pages_crawled,
                c.pages_failed,
                c.pages_skipped,
                c.pages_not_modified,
                c.pages_changed,
                c.duration_seconds.map(|d| format!(" · took {d} s")).unwrap_or_default()
            );
        }
        let total: i64 = cov
            .status_classes
            .iter()
            .map(|b| b.count)
            .sum::<i64>()
            .max(1);
        h.push_str("<table><tr><th>Response</th><th class=\"n\">URLs</th><th></th></tr>");
        for b in &cov.status_classes {
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=\"n\">{}</td><td><span class=\"bar\"><span style=\"width:{:.0}%\"></span></span></td></tr>",
                escape(&b.key),
                b.count,
                b.count as f64 * 100.0 / total as f64
            );
        }
        h.push_str("</table>");
        let k = &cov.counts;
        let _ = write!(
            h,
            "<table><tr><th>Pages that loaded (2xx)</th><th class=\"n\">Indexable</th><th class=\"n\">Not indexable</th>\
             <th class=\"n\">Error answers</th><th class=\"n\">In a sitemap</th><th class=\"n\">Indexable but not in a sitemap</th></tr>\
             <tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr></table><p>{}</p>",
            k.html_ok, k.indexable, k.non_indexable, k.error_pages, k.in_sitemap, k.indexable_not_in_sitemap,
            escape(&crate::coverage_text(k))
        );
        let t = &cov.timing;
        if t.samples > 0 {
            let _ = write!(
                h,
                "<p>Server response time over {} freshly fetched pages: median {:.0} ms, 90th percentile {:.0} ms, slowest {} ms.{}</p>",
                t.samples,
                t.p50_ms.unwrap_or_default(),
                t.p90_ms.unwrap_or_default(),
                t.max_ms.unwrap_or_default(),
                t.avg_words.map(|w| format!(" Average page length: {w:.0} words.")).unwrap_or_default()
            );
        }
        if !cov.depth.is_empty() {
            h.push_str("<h3>Pages by click depth</h3><table><tr><th>Clicks from start</th><th class=\"n\">Pages</th></tr>");
            for b in &cov.depth {
                let _ = write!(
                    h,
                    "<tr><td>{}</td><td class=\"n\">{}</td></tr>",
                    escape(&b.key),
                    b.count
                );
            }
            h.push_str("</table>");
        }
        if !cov.skipped.is_empty() {
            h.push_str(
                "<h3>Skipped URLs</h3><table><tr><th>Reason</th><th class=\"n\">URLs</th></tr>",
            );
            for b in &cov.skipped {
                let _ = write!(
                    h,
                    "<tr><td>{}</td><td class=\"n\">{}</td></tr>",
                    escape(&b.key),
                    b.count
                );
            }
            h.push_str("</table>");
        }
    }

    // Internal linking
    let ls = &r.link_structure;
    let _ = write!(
        h,
        "<h2>Internal linking</h2><p>{} page(s) with no incoming links found within crawled pages · {} page(s) more than three clicks from the start page.</p>",
        ls.orphan_pages, ls.deep_pages
    );
    if !ls.top_pages.is_empty() {
        h.push_str("<h3>Pages receiving the most internal links</h3><table><tr><th>URL</th><th class=\"n\">Internal links in</th><th class=\"n\">Share of link equity</th></tr>");
        for p in &ls.top_pages {
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{:.1}%</td></tr>",
                link(&p.url),
                p.inlinks.unwrap_or(0),
                p.pagerank * 100.0
            );
        }
        h.push_str("</table>");
    }
    if !ls.suggestions.is_empty() {
        h.push_str(
            "<h3>Suggested internal links</h3><p class=\"muted small\">The source page mentions the target page's topic \
             but does not link to it. Add a link only where it helps the reader.</p>\
             <table><tr><th>On page</th><th>Link the words</th><th>To</th></tr>",
        );
        for o in &ls.suggestions {
            let _ = write!(
                h,
                "<tr><td>{}</td><td>“{}”</td><td>{}</td></tr>",
                link(&o.source_url),
                escape(&o.anchor_text),
                link(&o.target_url)
            );
        }
        h.push_str("</table>");
    }

    // Search (observed Search Console data)
    if let Some(sr) = &r.search {
        let _ = write!(
            h,
            "<h2>Google Search performance</h2><p class=\"muted small\">Observed data from {} for {} · {} to {}, compared with {} to {}.</p>",
            escape(&sr.source),
            escape(&sr.site_url),
            sr.period_start,
            sr.period_end,
            sr.previous_start,
            sr.previous_end
        );
        h.push_str("<table><tr><th></th><th class=\"n\">Clicks</th><th class=\"n\">Impressions</th><th class=\"n\">Click-through</th><th class=\"n\">Avg. position</th></tr>");
        for (label, t) in [
            ("This period", &sr.current),
            ("Previous period", &sr.previous),
        ] {
            let _ = write!(
                h,
                "<tr><td>{label}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
                t.clicks,
                t.impressions,
                t.ctr.map(|c| format!("{:.2}%", c * 100.0)).unwrap_or_else(|| "–".into()),
                t.position.map(|p| format!("{p:.1}")).unwrap_or_else(|| "–".into())
            );
        }
        h.push_str("</table>");
        if !sr.opportunities.is_empty() {
            h.push_str("<h3>Search opportunities</h3><table><tr><th>Opportunity</th><th>Page / search</th><th>What to do</th></tr>");
            for o in &sr.opportunities {
                let mut target = String::new();
                if let Some(q) = &o.query {
                    let _ = write!(target, "“{}”", escape(q));
                }
                if let Some(p) = &o.page {
                    if !target.is_empty() {
                        target.push_str("<br>");
                    }
                    target.push_str(&link(p));
                }
                let _ = write!(
                    h,
                    "<tr><td>{}</td><td class=\"small\">{}</td><td class=\"small\">{}</td></tr>",
                    escape(&o.title),
                    target,
                    escape(&o.recommendation)
                );
            }
            h.push_str("</table>");
        }
        h.push_str("<ul class=\"small muted\">");
        for n in &sr.notes {
            let _ = write!(h, "<li>{}</li>", escape(n));
        }
        h.push_str("</ul>");
    }

    // Monitoring
    let m = &r.monitoring;
    h.push_str("<h2>Availability monitoring</h2>");
    if m.monitors.is_empty() {
        h.push_str("<p>No monitors are set up for this website.</p>");
    } else {
        h.push_str("<table><tr><th>Monitor</th><th>Type</th><th>State</th><th class=\"n\">Up (30 days)</th><th class=\"n\">Checks</th></tr>");
        for x in &m.monitors {
            let _ = write!(
                h,
                "<tr><td>{}<br><span class=\"muted small\">{}</span></td><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
                escape(&x.name),
                escape(&x.target),
                escape(&x.kind),
                escape(if x.enabled { &x.state } else { "disabled" }),
                x.up_ratio_30d.map(|u| format!("{:.2}%", u * 100.0)).unwrap_or_else(|| "–".into()),
                x.checks_30d
            );
        }
        h.push_str("</table>");
    }
    if !m.incidents.is_empty() {
        h.push_str("<h3>Incidents (open, or resolved in the last 30 days)</h3><table><tr><th>Incident</th><th>Severity</th><th>Status</th><th>Opened</th><th>Resolved</th></tr>");
        for i in &m.incidents {
            let _ = write!(
                h,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(&i.title),
                escape(&i.severity),
                escape(&i.status),
                i.opened_at.format("%Y-%m-%d %H:%M"),
                i.resolved_at
                    .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default()
            );
        }
        h.push_str("</table>");
    }

    // Trend
    if r.trend.len() > 1 {
        h.push_str(
            "<h2>Trend</h2><table><tr><th>Crawl finished</th><th class=\"n\">Pages</th><th class=\"n\">New</th>\
             <th class=\"n\">Fixed</th><th class=\"n\">Came back</th><th class=\"n\">Open critical+high after</th><th class=\"n\">Open total after</th></tr>",
        );
        for t in &r.trend {
            let (sh, tot) = t
                .open_by_severity
                .map(|o| ((o.critical + o.high).to_string(), o.total().to_string()))
                .unwrap_or_else(|| ("–".into(), "–".into()));
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
                t.finished_at.map(|f| f.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default(),
                t.pages_crawled,
                t.changes.opened,
                t.changes.resolved,
                t.changes.regressed,
                sh,
                tot
            );
        }
        h.push_str("</table>");
    }

    // Every open kind of issue, in priority order
    if !r.all_issue_groups.is_empty() {
        let _ = write!(
            h,
            "<h2>All open issues ({})</h2><p class=\"muted small\">In priority order. Ask the report provider for additional stored details.</p><table class=\"small\"><tr><th class=\"n\">#</th><th>Issue</th>\
             <th>Priority group</th><th class=\"n\">Confidence</th><th>Scope</th><th>Rule</th></tr>",
            r.all_issue_groups.len()
        );
        for (n, i) in r.all_issue_groups.iter().enumerate() {
            let _ = write!(
                h,
                "<tr><td class=\"n\">{}</td><td>{} {}</td><td>{}</td><td class=\"n\">{}</td><td>{}</td><td>{}</td></tr>",
                n + 1,
                badge(&i.severity),
                escape(&i.title),
                escape(&i.priority_label),
                crate::confidence_label(i.confidence),
                escape(&crate::scope_text(i)),
                escape(&i.rule_id)
            );
        }
        h.push_str("</table>");
    }

    h.push_str(
        "<h2>How to read this report</h2><ul class=\"small\">\
         <li><b>Severity</b> is how much an issue can hurt visitors or search visibility: critical, high, medium, low, info.</li>\
         <li><b>Type</b>: <i>error</i> = confirmed technical fault; <i>best practice</i> = widely accepted recommendation; \
         <i>heuristic</i> = inference that can be wrong; <i>experimental</i> = idea worth testing.</li>\
         <li>An issue counts as <b>fixed</b> when a later crawl checked the page again and did not see that specific finding any more; it does not prove the whole page is healthy. If it returns, it is reported as <b>came back</b>.</li>\
         <li>Technical findings come only from this platform's crawls and monitors. A few checks are inferences (marked heuristic, usually with lower confidence). Search figures, when shown, are observed Google Search Console data for the stated period.</li>",
    );
    let _ = write!(h, "<li>{}</li></ul>", escape(crate::CONFIDENCE_NOTE));
    h.push_str("</main></body></html>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_drops_control_chars() {
        assert_eq!(
            escape("<script>\"x\"&'y'\u{0007}"),
            "&lt;script&gt;&quot;x&quot;&amp;&#39;y&#39;"
        );
    }

    #[test]
    fn links_only_for_http() {
        assert!(link("javascript:alert(1)").starts_with("javascript:alert(1)"));
        assert!(!link("javascript:alert(1)").contains("<a"));
        assert!(link("https://ex.com/a?b=\"<x>")
            .contains("href=\"https://ex.com/a?b=&quot;&lt;x&gt;\""));
    }
}
