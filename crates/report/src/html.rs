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
            escape(&shorten(url, 90))
        )
    } else {
        escape(url)
    }
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

fn badge(sev: &str) -> String {
    let class = match sev {
        "critical" | "high" | "medium" | "low" | "info" => sev,
        _ => "info",
    };
    format!("<span class=\"sev {class}\">{}</span>", escape(sev))
}

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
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
@media print{body{padding:0}a{color:#1d2433;text-decoration:none}h2{break-after:avoid}.box,tr{break-inside:avoid}}";

pub fn render(r: &SiteReport) -> String {
    let mut h = String::with_capacity(64 * 1024);
    let _ = write!(
        h,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex,nofollow\">\
         <title>SEO report: {}</title><style>{STYLE}</style></head><body>",
        escape(&r.website.primary_domain)
    );
    let _ = write!(
        h,
        "<h1>Technical SEO report: {}</h1><p class=\"muted\">{} · generated {}</p>",
        escape(&r.website.name),
        escape(&r.website.primary_domain),
        r.generated_at.format("%Y-%m-%d %H:%M UTC")
    );
    let _ = write!(
        h,
        "<p class=\"headline\">{}</p>",
        escape(&r.summary.headline)
    );

    // Key figures
    let s = &r.summary;
    let _ = write!(
        h,
        "<div class=\"cards\">\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">pages checked</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">without critical or high issues</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">critical + high open</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">confirmed fixed last crawl</div></div>\
         <div class=\"card\"><div class=\"v\">{}</div><div class=\"l\">open incidents</div></div></div>",
        s.pages_checked,
        s.share_without_serious_issues.map(pct).unwrap_or_else(|| "–".into()),
        s.open_findings.critical + s.open_findings.high,
        s.changes_since_previous_crawl.resolved,
        s.active_incidents
    );

    // Basis
    let _ = write!(
        h,
        "<h2>What this report is based on</h2><p>{}</p>",
        escape(&r.basis.statement)
    );
    if !r.basis.limitations.is_empty() {
        h.push_str("<ul class=\"small\">");
        for l in &r.basis.limitations {
            let _ = write!(h, "<li>{}</li>", escape(l));
        }
        h.push_str("</ul>");
    }

    // Quick wins + action plan
    if !r.quick_wins.is_empty() {
        h.push_str("<h2>Quick wins</h2><p class=\"muted small\">Low-effort fixes of medium severity or higher.</p><ul>");
        for i in &r.quick_wins {
            let _ = write!(
                h,
                "<li>{} <b>{}</b>: {} ({} affected)</li>",
                badge(&i.severity),
                escape(&i.title),
                escape(&i.recommendation),
                i.affected
            );
        }
        h.push_str("</ul>");
    }
    if !r.action_plan.is_empty() {
        h.push_str(
            "<h2>Fix these first</h2><p class=\"muted small\">Ranked by severity, confidence and number of \
             affected pages, relative to the effort.</p>",
        );
        for (n, i) in r.action_plan.iter().enumerate() {
            let _ = write!(
                h,
                "<div class=\"box\"><b>{}. {}</b> {} <span class=\"muted small\">{} · {} · effort {} · {} affected{}</span>\
                 <p class=\"rec\"><b>What to do:</b> {}</p><p class=\"rec muted small\"><b>Why it matters:</b> {}</p>",
                n + 1,
                escape(&i.title),
                badge(&i.severity),
                escape(&seo_audit::rules::category_label(&i.category)),
                escape(&i.classification.replace('_', " ")),
                escape(&i.effort),
                i.affected,
                if i.regressions > 0 {
                    format!(" · came back {} time(s)", i.regressions)
                } else {
                    String::new()
                },
                escape(&i.recommendation),
                escape(&i.impact)
            );
            if !i.example_urls.is_empty() {
                h.push_str("<p class=\"rec small\">Examples: ");
                let links: Vec<String> = i.example_urls.iter().map(|u| link(u)).collect();
                h.push_str(&links.join(", "));
                h.push_str("</p>");
            }
            h.push_str("</div>");
        }
    }

    // Changes
    if !r.changes.is_empty() {
        let c = &r.summary.changes_since_previous_crawl;
        let _ = write!(
            h,
            "<h2>Changes since the previous crawl</h2><p>{} new · {} confirmed fixed · {} came back</p>\
             <table><tr><th>Change</th><th>Severity</th><th>Issue</th><th>URL</th></tr>",
            c.opened, c.resolved, c.regressed
        );
        for ch in &r.changes {
            let label = match ch.kind.as_str() {
                "opened" => "new",
                "resolved" => "fixed",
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
            "<table><tr><th>HTML pages</th><th class=\"n\">Indexable</th><th class=\"n\">Not indexable</th>\
             <th class=\"n\">In a sitemap</th><th class=\"n\">Indexable but not in a sitemap</th></tr>\
             <tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr></table>",
            k.html_ok, k.indexable, k.non_indexable, k.in_sitemap, k.indexable_not_in_sitemap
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
        "<h2>Internal linking</h2><p>{} orphan page(s) (no internal links point to them) · {} page(s) more than three clicks from the start page.</p>",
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

    h.push_str(
        "<h2>How to read this report</h2><ul class=\"small\">\
         <li><b>Severity</b> is how much an issue can hurt visitors or search visibility: critical, high, medium, low, info.</li>\
         <li><b>Type</b>: <i>error</i> = confirmed technical fault; <i>best practice</i> = widely accepted recommendation; \
         <i>heuristic</i> = inference that can be wrong; <i>experimental</i> = idea worth testing.</li>\
         <li>An issue counts as <b>fixed</b> only when a later crawl confirms it is gone. If it returns, it is reported as <b>came back</b>.</li>\
         <li>Technical findings come only from this platform's crawls and monitors. Search figures, when shown, are observed Google Search Console data for the stated period. Nothing is estimated.</li></ul>",
    );
    h.push_str("</body></html>");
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
