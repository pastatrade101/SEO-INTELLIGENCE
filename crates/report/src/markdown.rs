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

fn health(m: &mut String, x: &crate::health::Health) {
    let score = x
        .score
        .map_or_else(|| "No score".to_string(), |s| format!("{s}/100"));
    let _ = writeln!(
        m,
        "## Technical SEO Health\n\n**{score} — {}**  \n{} pages checked · {}  \n_{}_\n",
        escape(&x.label),
        x.pages_checked,
        escape(&x.crawl_status_label),
        escape(&x.crawl_note)
    );
    if !x.factors.is_empty() {
        m.push_str("Main factors that lowered the score:\n\n");
        for (n, f) in x.factors.iter().take(3).enumerate() {
            let _ = writeln!(
                m,
                "{}. {} – {}, {:.1} points, {} in this check (`{}`)",
                n + 1,
                escape(&f.title),
                escape(&f.area_label),
                f.points,
                f.observed,
                f.rule_id
            );
        }
        m.push('\n');
    }
    if let Some(c) = &x.ceiling {
        let _ = writeln!(m, "**Capped at {}:** {}\n", c.max, escape(&c.reason));
    }
    m.push_str("How this score works:\n\n");
    for line in &x.method {
        let _ = writeln!(m, "- {}", escape(line));
    }
    let _ = writeln!(m, "\n_{}_\n", escape(&x.disclaimer));
}

fn insights(m: &mut String, r: &SiteReport) {
    if let Some(x) = &r.insights.rerun {
        let _ = writeln!(m, "> **Partial crawl.** {}\n", escape(&x.text));
    }
    for c in &r.insights.caveats {
        let _ = writeln!(
            m,
            "> **Read with care: {}.** {}\n",
            escape(&c.title),
            escape(&c.text)
        );
    }
}

fn fixes(m: &mut String, r: &SiteReport) {
    let i = &r.insights;
    if i.fixes.is_empty() && i.tool_speed.is_none() {
        return;
    }
    m.push_str("## Speed and crawling, biggest first\n\n");
    for (n, f) in i.fixes.iter().enumerate() {
        let _ = writeln!(m, "{}. **{}** {}", n + 1, escape(&f.title), escape(&f.text));
    }
    if let Some(t) = &i.tool_speed {
        let _ = writeln!(m, "\n_This check's own speed: {}_", escape(t));
    }
    m.push('\n');
}

pub fn render(r: &SiteReport) -> String {
    let z = &r.timezone;
    let mut m = String::new();
    let _ = writeln!(m, "# Technical SEO report: {}\n", escape(&r.website.name));
    let _ = writeln!(
        m,
        "{} · generated {}\n",
        escape(&r.website.primary_domain),
        z.format(r.generated_at)
    );
    if let Some(c) = &r.basis.crawl {
        let _ = writeln!(m, "| | |\n|---|---|");
        let _ = writeln!(m, "| Start URL | {} |", url(&c.start_url));
        if let Some(f) = c.finished_at {
            let _ = writeln!(m, "| Crawl finished | {} |", z.format(f));
        }
        if let Some(d) = c.duration_seconds {
            let _ = writeln!(m, "| Crawl duration | {d} s |");
        }
        let _ = writeln!(m, "| Method | {} |\n", escape(&r.method_summary()));
    }
    let _ = writeln!(m, "> {}\n", escape(&r.summary.headline));
    health(&mut m, &r.health);
    insights(&mut m, r);

    let s = &r.summary;
    let _ = writeln!(
        m,
        "| Pages checked | Pages with serious issues | Pages with any issue | Open findings | Active incidents |"
    );
    let _ = writeln!(m, "|---:|---:|---:|---:|---:|");
    let _ = writeln!(
        m,
        "| {} | {} | {} | {} across {} kinds | {} |\n",
        s.pages_checked,
        s.pages_with_serious_issues,
        s.pages_with_any_issue,
        s.open_findings.total(),
        s.issue_groups,
        s.active_incidents
    );
    let _ = writeln!(
        m,
        "_Pages checked: URLs that answered with any HTTP status in the latest crawl. Serious: at least one critical or high finding. \
         A page can have several findings, so findings and pages are counted separately and never added together._\n"
    );
    let _ = writeln!(m, "Open occurrences: {} observed in the latest crawl; {} remain open but were not rechecked.\n", r.all_issue_groups.iter().map(|i| i.observed_latest).sum::<i64>(), r.all_issue_groups.iter().map(|i| i.not_rechecked).sum::<i64>());
    if s.baseline && r.basis.crawl.is_some() {
        m.push_str("This first analysed crawl is the baseline. Later crawls can show changes for pages that are rechecked.\n\n");
    }

    if r.basis.crawl.is_some() {
        m.push_str("## Fix these first\n\n");
        if r.all_issue_groups.is_empty() {
            m.push_str("No open issues were found in the latest analysed crawl.\n\n");
        } else {
            let _ = writeln!(m, "_{}_\n", escape(crate::PRIORITY_ORDER));
            let _ = writeln!(m, "_{}_\n", escape(crate::CONFIDENCE_NOTE));
            if let Some(u) = &r.details_url {
                let _ = writeln!(m, "Every affected URL, with full evidence: {}\n", url(u));
            }
            let shown = r.all_issue_groups.len().min(crate::TOP_ACTIONS);
            for (n, i) in r.all_issue_groups.iter().take(shown).enumerate() {
                let _ = writeln!(
                    m,
                    "{}. **{}** · {} · {} · confidence: {} · {} · effort {}\n   - What to do: {}\n   - Why it matters: {}",
                    n + 1,
                    escape(&i.title),
                    escape(&i.severity),
                    escape(&i.priority_label),
                    crate::confidence_label(i.confidence),
                    escape(&crate::scope_text(i)),
                    escape(&i.effort),
                    escape(&i.recommendation),
                    escape(&i.impact)
                );
                if let Some(t) = crate::root_cause_text(i) {
                    let _ = writeln!(m, "   - Shared root cause: {}", escape(&t));
                }
                let _ = writeln!(m, "   - Why this position: {}", escape(&i.priority_reason));
                if !i.example_urls.is_empty() {
                    let ex: Vec<String> = i.example_urls.iter().take(3).map(|u| url(u)).collect();
                    let _ = writeln!(
                        m,
                        "   - Examples ({} of {}): {}",
                        ex.len(),
                        i.affected.max(ex.len() as i64),
                        ex.join(", ")
                    );
                    for u in i.example_urls.iter().take(3) {
                        let ev = crate::evidence_for(i, u);
                        if !ev.is_empty() {
                            let lines: Vec<String> = ev.iter().map(|l| escape(l)).collect();
                            let _ = writeln!(m, "     - Seen at {}: {}", url(u), lines.join("; "));
                        }
                    }
                }
            }
            if r.all_issue_groups.len() > shown {
                let _ = writeln!(
                    m,
                    "\nShowing the top {shown} of {} kinds of issue. All of them are listed under \"All open issues\" below; ask the report provider for any additional stored details.",
                    r.all_issue_groups.len()
                );
            }
            m.push('\n');
        }
    }

    if !r.quick_wins.is_empty() {
        m.push_str("## Quick wins\n\n_Low-effort fixes. They are listed separately and are not ranked above outages._\n\n");
        for i in &r.quick_wins {
            let _ = writeln!(
                m,
                "- **{}** ({}, {}): {}",
                escape(&i.title),
                escape(&i.severity),
                escape(&crate::scope_text(i)),
                escape(&i.recommendation)
            );
        }
        m.push('\n');
    }

    fixes(&mut m, r);

    if !r.tool_configuration.is_empty() {
        m.push_str("## Settings to change for the next crawl\n\n_These are settings of this tool, not fixes to the website._\n\n");
        for t in &r.tool_configuration {
            let _ = writeln!(m, "- {}", escape(t));
        }
        m.push('\n');
    }

    if r.basis.crawl.is_some() {
        m.push_str("## Changes since the previous crawl\n\n");
        if s.baseline {
            m.push_str(
                "There is no earlier crawl to compare with. This crawl is the baseline.\n\n",
            );
        } else {
            let c = &s.changes_since_previous_crawl;
            let _ = writeln!(
                m,
                "{} new · {} fixed (no longer seen when rechecked) · {} came back.\n\n{}\n",
                c.opened,
                c.resolved,
                c.regressed,
                escape(&crate::changes_note(
                    c,
                    r.changes.len(),
                    r.details_url.is_some()
                ))
            );
            if !r.changes.is_empty() {
                m.push_str("| Change | Severity | Issue | URL |\n|---|---|---|---|\n");
                for ch in &r.changes {
                    let label = match ch.kind.as_str() {
                        "opened" => "new",
                        "resolved" => "no longer seen",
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
        }
    }

    if let Some(a) = &r.basis.crawl_activity {
        m.push_str("## What the crawler did\n\n| | |\n|---|---:|\n");
        for (l, v) in a.rows() {
            let _ = writeln!(m, "| {} | {} |", l, escape(&v));
        }
        m.push('\n');
    }

    let _ = writeln!(
        m,
        "## What this report is based on\n\n{}\n",
        escape(&r.statement_in_zone())
    );
    for l in &r.basis.limitations {
        let _ = writeln!(m, "- {}", escape(l));
    }
    m.push('\n');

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
        let _ = writeln!(m, "\n{}\n", escape(&crate::coverage_text(k)));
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
        "## Internal linking\n\n{} page(s) with no incoming links found within crawled pages · {} page(s) more than three clicks deep\n",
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

    if !r.all_issue_groups.is_empty() {
        let _ = writeln!(
            m,
            "\n## All open issues ({})\n\n| # | Issue | Severity | Priority group | Confidence | Scope | Rule |\n|---:|---|---|---|---|---|---|",
            r.all_issue_groups.len()
        );
        for (n, i) in r.all_issue_groups.iter().enumerate() {
            let _ = writeln!(
                m,
                "| {} | {} | {} | {} | {} | {} | {} |",
                n + 1,
                escape(&i.title),
                escape(&i.severity),
                escape(&i.priority_label),
                crate::confidence_label(i.confidence),
                escape(&crate::scope_text(i)),
                escape(&i.rule_id)
            );
        }
    }

    m.push_str(
        "\n---\nTechnical findings come only from this platform's crawls and monitors. A few checks are inferences (marked heuristic, usually with lower confidence). \
         Fixed means a later crawl did not see that specific finding any more. Search figures, when shown, are observed Google Search Console data for the stated period.\n",
    );
    let _ = writeln!(m, "\n{}", escape(crate::CONFIDENCE_NOTE));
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
