//! Technical SEO audit of one crawl: rules, internal link graph and link
//! opportunities. No I/O: the crawler loads a [`model::Dataset`] and stores
//! the [`model::AuditResult`].

pub mod answer_content;
pub mod answer_readiness;
pub mod graph;
pub mod model;
pub mod opportunities;
pub mod placeholder;
pub mod rules;

use std::collections::BTreeMap;

use serde_json::json;

pub use model::*;

pub fn audit(ds: &Dataset) -> AuditResult {
    let graph = graph::Graph::build(ds);
    let issues = rules::run(ds, &graph);
    let opportunities = opportunities::find(ds, &graph);
    let mut by_severity: BTreeMap<&str, u64> = BTreeMap::new();
    let mut by_rule: BTreeMap<&str, u64> = BTreeMap::new();
    for i in &issues {
        *by_severity.entry(i.severity).or_default() += 1;
        *by_rule.entry(i.rule_id).or_default() += 1;
    }
    let fetched = ds.pages.iter().filter(|p| p.state == "done").count();
    let indexable = ds.pages.iter().filter(|p| p.indexable()).count();
    let max_depth = ds
        .pages
        .iter()
        .filter(|p| p.state == "done")
        .map(|p| p.depth)
        .max()
        .unwrap_or(0);
    let summary = json!({
        "pages_fetched": fetched,
        "pages_indexable": indexable,
        "max_click_depth": max_depth,
        "internal_edges": graph.inlinks.iter().map(|n| u64::from(*n)).sum::<u64>(),
        "issues_by_severity": by_severity,
        "issues_by_rule": by_rule,
        "link_opportunities": opportunities.len(),
    });
    AuditResult {
        graph: graph.metrics(ds),
        issues,
        opportunities,
        summary,
    }
}
