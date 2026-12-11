//! Markdown export (for tickets, chat or documents). Crawled text is
//! escaped so it cannot inject links, images, HTML or table breaks.

use std::fmt::Write as _;

use crate::SiteReport;

/// Escapes Markdown syntax and raw HTML in untrusted text, on one line.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '|' | '!' | '~' | '>' => {
                out.push('\\');
                out.push(c);
            }
            '<' => out.push_str("&lt;"),
            '&' => out.push_str("&amp;"),
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// URLs as inline code, so they are shown verbatim and never become
/// active links or images.
fn url(u: &str) -> String {
    let clean: String = u.chars().filter(|c| !c.is_control() && *c != '`').collect();
    format!("`{clean}`")
}

pub fn render(r: &SiteReport) -> String {
    let mut m = String::new();
    let _ = writeln!(m, "# Technical SEO report: {}\n", escape(&r.website.name));
    let _ = writeln!(
        m,
        "{} · generated {}\n",
        escape(&r.website.primary_domain),
        r.generated_at.format("%Y-%m-%d %H:%M UTC")
    );
    let _ = writeln!(m, "> {}\n", escape(&r.summary.headline));

    let s = &r.summary;
    let _ = writeln!(m, "| Pages checked | Without critical/high issues | Critical + high open | Fixed last crawl | Open incidents |");
    let _ = writeln!(m, "|---:|---:|---:|---:|---:|");
    let _ = writeln!(
        m,
        "| {} | {} | {} | {} | {} |\n",
        s.pages_checked,
        s.share_without_serious_issues
            .map(|x| format!("{:.0}%", x * 100.0))
            .unwrap_or_else(|| "–".into()),
        s.open_findings.critical + s.open_findings.high,
        s.changes_since_previous_crawl.resolved,
        s.active_incidents
    );

    let _ = writeln!(
        m,
        "## What this report is based on\n\n{}\n",
        escape(&r.basis.statement)
    );
    for l in &r.basis.limitations {
        let _ = writeln!(m, "- {}", escape(l));
    }
    m.push('\n');

    if !r.quick_wins.is_empty() {
        m.push_str("## Quick wins\n\n");
        for i in &r.quick_wins {
            let _ = writeln!(
                m,
                "- **{}** ({}, {} affected): {}",
                escape(&i.title),
                escape(&i.severity),
                i.affected,
                escape(&i.recommendation)
            );
        }
        m.push('\n');
    }

    if !r.action_plan.is_empty() {
        m.push_str("## Fix these first\n\n");
        for (n, i) in r.action_plan.iter().enumerate() {
            let _ = writeln!(
                m,
                "{}. **{}** · {} · {} · effort {} · {} affected\n   - What to do: {}\n   - Why it matters: {}",
                n + 1,
                escape(&i.title),
                escape(&i.severity),
                escape(&i.classification.replace('_', " ")),
                escape(&i.effort),
                i.affected,
                escape(&i.recommendation),
                escape(&i.impact)
            );
            if !i.example_urls.is_empty() {
                let ex: Vec<String> = i.example_urls.iter().map(|u| url(u)).collect();
                let _ = writeln!(m, "   - Examples: {}", ex.join(", "));
            }
        }
        m.push('\n');
    }

    if !r.changes.is_empty() {
        let c = &r.summary.changes_since_previous_crawl;
        let _ = writeln!(
            m,
            "## Changes since the previous crawl\n\n{} new · {} confirmed fixed · {} came back\n\n| Change | Severity | Issue | URL |\n|---|---|---|---|",
            c.opened, c.resolved, c.regressed
        );
        for ch in &r.changes {
            let label = match ch.kind.as_str() {
                "opened" => "new",
                "resolved" => "fixed",
                "regressed" => "came back",
                k => k,
            };
            let _ = writeln!(
                m,
                "| {} | {} | {} | {} |",
                escape(label),
                escape(&ch.severity),
                escape(&ch.title),
                ch.url
                    .as_deref()
                    .map(url)
                    .unwrap_or_else(|| "site-wide".into())
            );
        }
        m.push('\n');
    }

    m.push_str("## Open issues by area\n\n");
    if r.findings.by_category.is_empty() {
        m.push_str("No open issues.\n\n");
    } else {
        m.push_str("| Area | Critical | High | Medium | Low | Info | Total |\n|---|---:|---:|---:|---:|---:|---:|\n");
        for c in &r.findings.by_category {
            let t = &c.open;
            let _ = writeln!(
                m,
                "| {} | {} | {} | {} | {} | {} | {} |",
                escape(&c.label),
                t.critical,
                t.high,
                t.medium,
                t.low,
                t.info,
                t.total()
            );
        }
        m.push('\n');
        for c in &r.findings.by_category {
            let _ = writeln!(m, "### {}\n", escape(&c.label));
            for rule in &c.rules {
                let _ = writeln!(
                    m,
                    "- {} ({}, {}): {} affected",
                    escape(&rule.title),
                    escape(&rule.severity),
                    escape(&rule.rule_id),
                    rule.affected
                );
            }
            m.push('\n');
        }
    }

    if !r.worst_pages.is_empty() {
        m.push_str("## Pages that need the most attention\n\n| URL | Open | Critical | High |\n|---|---:|---:|---:|\n");
        for p in &r.worst_pages {
            let _ = writeln!(
                m,
                "| {} | {} | {} | {} |",
                url(&p.url),
                p.open_findings,
                p.critical,
                p.high
            );
        }
        m.push('\n');
    }

    if let Some(cov) = &r.coverage {
        m.push_str("## Crawl coverage\n\n| Response | URLs |\n|---|---:|\n");
        for b in &cov.status_classes {
            let _ = writeln!(m, "| {} | {} |", escape(&b.key), b.count);
        }
        let k = &cov.counts;
        let _ = writeln!(
            m,
            "\nHTML pages: {} · indexable {} · not indexable {} · in a sitemap {} · indexable but not in a sitemap {}\n",
            k.html_ok, k.indexable, k.non_indexable, k.in_sitemap, k.indexable_not_in_sitemap
        );
        if cov.timing.samples > 0 {
            let _ = writeln!(
                m,
                "Server response time ({} pages): median {:.0} ms, p90 {:.0} ms, slowest {} ms.\n",
                cov.timing.samples,
                cov.timing.p50_ms.unwrap_or_default(),
                cov.timing.p90_ms.unwrap_or_default(),
                cov.timing.max_ms.unwrap_or_default()
            );
        }
    }

    let ls = &r.link_structure;
    let _ = writeln!(
        m,
        "## Internal linking\n\n{} orphan page(s) · {} page(s) more than three clicks deep\n",
        ls.orphan_pages, ls.deep_pages
    );
    if !ls.suggestions.is_empty() {
        m.push_str("| On page | Link the words | To |\n|---|---|---|\n");
        for o in &ls.suggestions {
            let _ = writeln!(
                m,
                "| {} | \"{}\" | {} |",
                url(&o.source_url),
                escape(&o.anchor_text),
                url(&o.target_url)
            );
        }
        m.push('\n');
    }

    if let Some(sr) = &r.search {
        let _ = writeln!(
            m,
            "## Google Search performance\n\nObserved data from {} for {}: {} to {}, compared with {} to {}.\n",
            escape(&sr.source),
            url(&sr.site_url),
            sr.period_start,
            sr.period_end,
            sr.previous_start,
            sr.previous_end
        );
        m.push_str("| | Clicks | Impressions | Click-through | Avg. position |\n|---|---:|---:|---:|---:|\n");
        for (label, t) in [
            ("This period", &sr.current),
            ("Previous period", &sr.previous),
        ] {
            let _ = writeln!(
                m,
                "| {label} | {} | {} | {} | {} |",
                t.clicks,
                t.impressions,
                t.ctr
                    .map(|c| format!("{:.2}%", c * 100.0))
                    .unwrap_or_else(|| "–".into()),
                t.position
                    .map(|p| format!("{p:.1}"))
                    .unwrap_or_else(|| "–".into())
            );
        }
        m.push('\n');
        if !sr.opportunities.is_empty() {
            m.push_str("### Search opportunities\n\n");
            for o in &sr.opportunities {
                let mut target = Vec::new();
                if let Some(q) = &o.query {
                    target.push(format!("“{}”", escape(q)));
                }
                if let Some(p) = &o.page {
                    target.push(url(p));
                }
                let _ = writeln!(
                    m,
                    "- **{}** ({}): {}",
                    escape(&o.title),
                    target.join(", "),
                    escape(&o.recommendation)
                );
            }
            m.push('\n');
        }
        for n in &sr.notes {
            let _ = writeln!(m, "_{}_\n", escape(n));
        }
    }

    m.push_str("## Availability monitoring\n\n");
    if r.monitoring.monitors.is_empty() {
        m.push_str("No monitors are set up for this website.\n\n");
    } else {
        m.push_str("| Monitor | Type | State | Up (30 days) |\n|---|---|---|---:|\n");
        for x in &r.monitoring.monitors {
            let _ = writeln!(
                m,
                "| {} | {} | {} | {} |",
                escape(&x.name),
                escape(&x.kind),
                escape(if x.enabled { &x.state } else { "disabled" }),
                x.up_ratio_30d
                    .map(|u| format!("{:.2}%", u * 100.0))
                    .unwrap_or_else(|| "–".into())
            );
        }
        m.push('\n');
    }
    for i in &r.monitoring.incidents {
        let _ = writeln!(
            m,
            "- {} ({}, {}, opened {})",
            escape(&i.title),
            escape(&i.severity),
            escape(&i.status),
            i.opened_at.format("%Y-%m-%d %H:%M")
        );
    }

    m.push_str(
        "\n---\nTechnical findings come only from this platform's crawls and monitors. Search figures, when shown, are observed Google Search Console data for the stated period. Nothing is estimated.\n",
    );
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untrusted_text_cannot_inject_markdown() {
        let e = escape("[click](javascript:x) ![i](http://e/x.png) <b>|");
        assert!(!e.contains("]("));
        assert!(!e.contains("<b>"));
        assert!(e.contains("\\|"));
        assert_eq!(url("https://e.com/`x`"), "`https://e.com/x`");
    }
}
