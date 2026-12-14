//! `crawl.run`: runs a crawl, then analyses it (audit, link graph, link
//! opportunities, findings lifecycle) and raises an incident for new
//! serious problems.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use seo_audit::{
    Dataset, Hop, LinkInput, PageInput, PreviousState, ResourceInput, SiteInput, SitemapStatus,
};
use seo_crawler::html::PageData;
use seo_crawler::run::{run_crawl, RunOutcome};
use seo_db::crawls::{self as store, Crawl};
use seo_db::findings::{self, Candidate, NewOpportunity};
use seo_db::incidents::Raise;
use seo_job_engine::{JobContext, JobError, JobHandler};
use serde_json::{json, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{alerts, db_err, Deps};

pub struct CrawlRun {
    pub deps: Arc<Deps>,
}

/// Dropping a JoinHandle normally detaches its task. A lost job lease must
/// instead stop the crawl, releasing in-flight database transactions before
/// another worker reclaims the job.
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[async_trait]
impl JobHandler for CrawlRun {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let crawl_id: Uuid = ctx
            .job
            .payload
            .get("crawl_id")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| JobError::Permanent("missing crawl_id".into()))?;

        // Run in its own task so a panic anywhere in the crawl is caught
        // here instead of leaving the crawl marked as running.
        let (crawler, pool, cancel) = (
            self.deps.crawler.clone(),
            ctx.pool.clone(),
            ctx.cancel.clone(),
        );
        let mut task = AbortOnDrop(tokio::spawn(async move {
            run_crawl(&crawler, &pool, crawl_id, &cancel).await
        }));
        let joined = (&mut task.0).await;
        let result = match joined {
            Ok(Ok(outcome)) => Ok(outcome),
            Ok(Err(seo_crawler::run::CrawlError::Config(m))) => Err(JobError::Permanent(m)),
            Ok(Err(other)) => Err(JobError::Retryable(other.to_string())),
            Err(join) => {
                tracing::error!(crawl_id = %crawl_id, panicked = join.is_panic(), "crawl task stopped unexpectedly");
                Err(JobError::Retryable(
                    "the crawl stopped on an internal error".into(),
                ))
            }
        };
        let outcome = match result {
            Ok(o) => o,
            Err(e) => {
                // On the last attempt, end the crawl as failed so it does not
                // stay "running" forever and block the next crawl of the site.
                // Pages fetched so far stay stored.
                let last =
                    matches!(e, JobError::Permanent(_)) || ctx.job.attempts >= ctx.job.max_attempts;
                if last {
                    if let Err(db) = mark_failed(&ctx.pool, crawl_id).await {
                        tracing::error!(crawl_id = %crawl_id, error = %db, "could not mark the crawl failed");
                    }
                } else {
                    tracing::warn!(crawl_id = %crawl_id, attempt = ctx.job.attempts, "crawl attempt failed; it resumes on the next attempt");
                }
                return Err(e);
            }
        };

        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let crawl = store::load_crawl(&mut conn, crawl_id)
            .await
            .map_err(db_err)?;
        // Analyse completed crawls (also when an earlier attempt crashed
        // between finishing the crawl and storing the analysis).
        let analyse = matches!(outcome, RunOutcome::Completed)
            || (outcome == RunOutcome::NotRunnable
                && crawl.status == "completed"
                && crawl.analysis.is_none());
        if !analyse {
            return Ok(json!({"outcome": outcome, "status": crawl.status}));
        }
        let summary = analyse_crawl(&mut conn, &self.deps, &crawl).await?;
        Ok(json!({"outcome": outcome, "analysis": summary}))
    }
}

/// Ends a crawl that could not finish after its last attempt. Only a crawl
/// that is still queued or running is changed (not one that was cancelled
/// or completed meanwhile). The message is generic: details go to the logs.
async fn mark_failed(pool: &sqlx::PgPool, crawl_id: Uuid) -> Result<(), seo_db::DbError> {
    let mut conn = pool.acquire().await?;
    let crawl = store::load_crawl(&mut conn, crawl_id).await?;
    if matches!(crawl.status.as_str(), "queued" | "running") {
        store::finish(
            &mut conn,
            crawl_id,
            "failed",
            Some("engine_error"),
            Some("The crawl stopped after repeated internal errors. Pages checked before that are kept; start a new crawl to try again."),
        )
        .await?;
    }
    Ok(())
}

fn as_u16(v: Option<i32>) -> Option<u16> {
    v.and_then(|s| u16::try_from(s).ok())
}

/// Loads the crawl into an audit dataset.
pub async fn load_dataset(conn: &mut PgConnection, crawl: &Crawl) -> Result<Dataset, JobError> {
    let rows = store::analysis_pages(conn, crawl.id)
        .await
        .map_err(db_err)?;
    let links = store::analysis_links(conn, crawl.id)
        .await
        .map_err(db_err)?;
    let resources = store::analysis_resources(conn, crawl.id)
        .await
        .map_err(db_err)?;
    let stats = &crawl.stats;

    let pages = rows
        .into_iter()
        .map(|r| {
            let data = r.data.unwrap_or(Value::Null);
            let mut html: Option<PageData> = data
                .get("page")
                .cloned()
                .and_then(|p| serde_json::from_value(p).ok());
            if let Some(h) = html.as_mut() {
                h.text = r.text_content.clone().unwrap_or_default();
            }
            let redirects = r
                .redirect_chain
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .map(|h| Hop {
                            url: h["url"].as_str().unwrap_or_default().to_string(),
                            status: h["status"].as_u64().unwrap_or(0) as u16,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let headers: HashMap<String, String> = r
                .headers
                .as_ref()
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| {
                            v.as_str().map(|s| (k.to_ascii_lowercase(), s.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let previous = data
                .get("previous")
                .filter(|p| p.is_object())
                .map(|p| PreviousState {
                    status: p["status"].as_u64().map(|s| s as u16),
                    noindex: p["noindex"].as_bool().unwrap_or(false),
                    canonical: p["canonical"].as_str().map(str::to_string),
                    title: p["title"].as_str().map(str::to_string),
                });
            PageInput {
                page_id: r.page_id,
                crawl_page_id: r.crawl_page_id,
                url: r.url,
                state: r.state,
                skip_reason: r.skip_reason,
                depth: r.depth.max(0) as u32,
                in_sitemap: r.in_sitemap,
                status: as_u16(r.status_code),
                error_kind: r.error_kind,
                final_url: r.final_url,
                redirects,
                content_type: r.content_type,
                headers,
                x_robots_tag: r.x_robots_tag,
                // Only pages whose current fetch produced HTML have content.
                html: if as_u16(r.status_code) == Some(200) {
                    html
                } else {
                    None
                },
                // A reused 304 snapshot may contain a previous crawl's
                // render. Never treat that as a fresh browser observation.
                rendered_html: if r.snapshot_crawl_id == Some(crawl.id) {
                    data.get("rendered_page")
                        .cloned()
                        .and_then(|p| serde_json::from_value(p).ok())
                } else {
                    None
                },
                render_info: if r.snapshot_crawl_id == Some(crawl.id) {
                    data.get("render_info").cloned()
                } else {
                    None
                },
                canonical_abs: r.canonical,
                content_hash: r.content_hash,
                simhash: r.simhash.map(|h| h as u64),
                previous,
                sitemap_url: r.sitemap_url,
                observations: r
                    .observations
                    .and_then(|o| serde_json::from_value(o).ok())
                    .unwrap_or_default(),
                recheck: r.recheck.and_then(|o| serde_json::from_value(o).ok()),
                fetched_at: r
                    .fetched_at
                    .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                response_ms: r.response_ms.and_then(|m| u32::try_from(m).ok()),
            }
        })
        .collect();

    let links = links
        .into_iter()
        .map(|l| LinkInput {
            from: l.from_page_id,
            to_url: l.to_url,
            to_page: l.to_page_id,
            kind: l.kind,
            internal: l.internal,
            nofollow: l.nofollow,
            anchor: l.anchor,
        })
        .collect();
    let resources = resources
        .into_iter()
        .map(|r| ResourceInput {
            url: r.url,
            kind: r.kind,
            internal: r.internal,
            checked: r.checked,
            status: as_u16(r.status_code),
            error_kind: r.error_kind,
        })
        .collect();
    let sitemaps = stats["sitemaps"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| SitemapStatus {
                    url: s["url"].as_str().unwrap_or_default().to_string(),
                    ok: s["ok"].as_bool().unwrap_or(false),
                    error: s["error"].as_str().map(str::to_string),
                    urls: s["urls"].as_u64().unwrap_or(0) as u32,
                })
                .collect()
        })
        .unwrap_or_default();
    let dropped_params = stats["dropped_params"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n)))
                .collect()
        })
        .unwrap_or_default();
    Ok(Dataset {
        site: SiteInput {
            start_url: crawl.start_url.clone(),
            robots_status: stats["robots_status"]
                .as_str()
                .unwrap_or("fetched")
                .to_string(),
            robots_blocks_start: stats["robots_blocks_start"].as_bool().unwrap_or(false),
            sitemaps,
            http_redirects_to_https: stats["http_redirects_to_https"].as_bool(),
            dropped_params,
            trap_skips: stats["trap_skips"].as_u64().unwrap_or(0),
            complete: stats["complete"].as_bool().unwrap_or(false),
        },
        pages,
        links,
        resources,
    })
}

/// A person pressed Stop while the crawl was being analysed: end it as
/// cancelled. Called only before anything is stored, so a stopped crawl never
/// leaves half-written findings behind.
async fn stopped_during_analysis(
    conn: &mut PgConnection,
    crawl_id: Uuid,
) -> Result<bool, JobError> {
    let flags = store::control_flags(conn, crawl_id).await.map_err(db_err)?;
    if flags.cancel {
        store::finish(conn, crawl_id, "cancelled", Some("cancelled"), None)
            .await
            .map_err(db_err)?;
    }
    Ok(flags.cancel)
}

pub async fn analyse_crawl(
    conn: &mut PgConnection,
    deps: &Deps,
    crawl: &Crawl,
) -> Result<Value, JobError> {
    let cancelled = || json!({"cancelled": true});
    if stopped_during_analysis(conn, crawl.id).await? {
        return Ok(cancelled());
    }
    let ds = load_dataset(conn, crawl).await?;
    if stopped_during_analysis(conn, crawl.id).await? {
        return Ok(cancelled());
    }
    // The saved robots.txt text, for AI Answer Readiness. Missing text (older
    // crawls) only makes those checks "not checked".
    let robots_txt = store::robots_txt(conn, crawl.id).await.unwrap_or_else(|e| {
        tracing::warn!(crawl_id = %crawl.id, error = %e, "could not read saved robots.txt");
        None
    });
    let facts = ReadinessFacts::from_crawl(crawl);
    // CPU-bound: keep it off the async executor threads.
    let result = tokio::task::spawn_blocking(move || {
        let r = seo_audit::audit(&ds);
        let readiness = facts.analyse(&ds, &r.issues, robots_txt.as_deref());
        (ds, r, readiness)
    })
    .await
    .map_err(|e| JobError::Retryable(format!("audit task failed: {e}")))?;
    let (ds, result, readiness) = result;
    if stopped_during_analysis(conn, crawl.id).await? {
        return Ok(cancelled());
    }

    let graph: Vec<(Uuid, i32, f64)> = result
        .graph
        .iter()
        .map(|g| (g.crawl_page_id, g.inlinks as i32, g.pagerank))
        .collect();
    store::store_graph_metrics(conn, crawl.id, &graph)
        .await
        .map_err(db_err)?;

    let candidates: Vec<Candidate> = result
        .issues
        .iter()
        .map(|i| Candidate {
            rule_id: i.rule_id.to_string(),
            fingerprint: i.fingerprint.clone(),
            page_id: i.page_id,
            url: i.url.clone(),
            category: i.category.to_string(),
            severity: i.severity.to_string(),
            confidence: i.confidence,
            classification: i.classification.to_string(),
            title: i.title.clone(),
            evidence: i.evidence.clone(),
            recommendation: i.recommendation.to_string(),
            effort: i.effort.to_string(),
            impact: i.impact.to_string(),
        })
        .collect();
    // Only pages this crawl could actually read can show that a finding is
    // gone. A failed fetch or a 5xx/429 answer says nothing about the page's
    // title, links or other findings, so they stay open ("not rechecked").
    let covered: Vec<Uuid> = ds
        .pages
        .iter()
        .filter(|p| rechecked(p))
        .map(|p| p.page_id)
        .collect();
    // A rendering difference can only be resolved by a fresh browser render.
    let rendered_pages: Vec<Uuid> = ds
        .pages
        .iter()
        .filter(|p| p.rendered_html.is_some())
        .map(|p| p.page_id)
        .collect();
    // Site-level findings are only resolved by a crawl that saw everything.
    let site_covered = ds.site.complete && crawl.stop_reason.is_none();
    let rec = findings::reconcile(
        conn,
        crawl.organization_id,
        crawl.website_id,
        crawl.id,
        &candidates,
        &covered,
        &rendered_pages,
        site_covered,
    )
    .await
    .map_err(db_err)?;

    let opps: Vec<NewOpportunity> = result
        .opportunities
        .iter()
        .map(|o| NewOpportunity {
            source_page_id: o.source_page_id,
            target_page_id: o.target_page_id,
            source_url: o.source_url.clone(),
            target_url: o.target_url.clone(),
            anchor_text: o.anchor_text.clone(),
            context: o.context.clone(),
            score: o.score,
            reason: o.reason.clone(),
        })
        .collect();
    findings::replace_opportunities(
        conn,
        crawl.organization_id,
        crawl.website_id,
        crawl.id,
        &opps,
    )
    .await
    .map_err(db_err)?;

    // AI Answer Readiness is separate and additive: it is stored on its own
    // and never changes findings or the health score. Failing to store it
    // must not fail the SEO analysis.
    if let Err(e) = store::set_answer_readiness(conn, crawl.id, &readiness).await {
        tracing::warn!(crawl_id = %crawl.id, error = %e, "could not store AI Answer Readiness");
    }

    let mut summary = result.summary.clone();
    summary["findings"] = json!({
        "opened": rec.opened,
        "regressed": rec.regressed,
        "resolved": rec.resolved,
        "still_open": rec.still_open,
        "open_by_severity": findings::open_counts_snapshot(conn, crawl.website_id).await.map_err(db_err)?,
    });
    store::set_analysis(conn, crawl.id, &summary)
        .await
        .map_err(db_err)?;

    // One incident per website groups serious new problems; it recovers
    // when no critical or high finding remains open.
    let key = format!("crawl:{}", crawl.website_id);
    let serious: Vec<&(Uuid, String, String)> = rec
        .new_or_regressed
        .iter()
        .filter(|(_, sev, _)| sev == "critical" || sev == "high")
        .collect();
    if !serious.is_empty() {
        let critical = serious.iter().any(|(_, s, _)| s == "critical");
        let titles: Vec<&str> = serious
            .iter()
            .take(10)
            .map(|(_, _, t)| t.as_str())
            .collect();
        let host = url::Url::parse(&crawl.start_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let title = format!("New SEO problems detected on {host}");
        let message = format!(
            "{} new or regressed critical/high finding(s)",
            serious.len()
        );
        alerts::raise(
            conn,
            deps,
            &Raise {
                org_id: crawl.organization_id,
                website_id: Some(crawl.website_id),
                dedup_key: &key,
                source: "crawl",
                title: &title,
                severity: if critical { "critical" } else { "warning" },
                event_kind: "findings",
                message: &message,
                details: &json!({"crawl_id": crawl.id, "examples": titles, "count": serious.len()}),
            },
        )
        .await?;
    } else {
        let open_serious: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM findings WHERE website_id = $1 AND status = 'open' AND severity IN ('critical', 'high')",
        )
        .bind(crawl.website_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(|e| JobError::Retryable(e.to_string()))?;
        if open_serious == 0 {
            alerts::recover(
                conn,
                deps,
                crawl.organization_id,
                &key,
                "No critical or high findings remain open",
                &json!({"crawl_id": crawl.id}),
            )
            .await?;
        }
    }
    Ok(summary)
}

/// Whether this crawl read the page well enough to show that a finding on
/// it is gone. Only a successful HTML response can recheck content findings.
/// What AI Answer Readiness needs from the crawl row, owned so it can move
/// into the blocking analysis task.
struct ReadinessFacts {
    crawl_id: Uuid,
    started_at: Option<String>,
    finished_at: Option<String>,
    stop_reason: Option<String>,
    stats: Value,
    max_pages: Option<u64>,
    agents: Vec<String>,
}

impl ReadinessFacts {
    fn from_crawl(c: &Crawl) -> Self {
        let time = |t: Option<chrono::DateTime<chrono::Utc>>| {
            t.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        };
        Self {
            crawl_id: c.id,
            started_at: time(c.started_at),
            finished_at: time(c.finished_at),
            stop_reason: c.stop_reason.clone(),
            stats: c.stats.clone(),
            max_pages: c.config.get("max_pages").and_then(Value::as_u64),
            agents: c
                .config
                .get("ai_user_agents")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn analyse(
        &self,
        ds: &seo_audit::Dataset,
        issues: &[seo_audit::Issue],
        robots_txt: Option<&str>,
    ) -> Value {
        use seo_audit::answer_readiness as ar;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        ar::analyse(&ar::Input {
            ds,
            issues,
            robots: ar::RobotsInput {
                status: self.stats.get("robots_status").and_then(Value::as_str),
                body: robots_txt,
                url: self.stats.get("robots_url").and_then(Value::as_str),
                fetched_at: self.stats.get("robots_fetched_at").and_then(Value::as_str),
            },
            crawl: ar::CrawlFacts {
                crawl_id: Some(self.crawl_id),
                started_at: self.started_at.clone(),
                finished_at: self.finished_at.clone(),
                stop_reason: self.stop_reason.as_deref(),
                stats: Some(&self.stats),
                max_pages: self.max_pages,
            },
            agents: &self.agents,
            now: &now,
        })
    }
}

fn rechecked(p: &seo_audit::PageInput) -> bool {
    p.is_html_ok()
}

#[cfg(test)]
mod recheck_tests {
    use super::{rechecked, AbortOnDrop};
    use seo_audit::PageInput;

    fn page(state: &str, status: Option<u16>) -> PageInput {
        PageInput {
            state: state.into(),
            status,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn abandoning_a_crawl_job_aborts_its_child_task() {
        struct SignalOnDrop(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for SignalOnDrop {
            fn drop(&mut self) {
                if let Some(tx) = self.0.take() {
                    let _ = tx.send(());
                }
            }
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let task = AbortOnDrop(tokio::spawn(async move {
            let _signal = SignalOnDrop(Some(tx));
            let _ = started_tx.send(());
            std::future::pending::<()>().await;
        }));
        assert!(started_rx.await.is_ok());
        drop(task);
        assert!(matches!(
            tokio::time::timeout(std::time::Duration::from_secs(1), rx).await,
            Ok(Ok(()))
        ));
    }

    #[test]
    fn only_readable_answers_can_resolve_findings() {
        assert!(!rechecked(&page("done", Some(200)))); // No usable HTML snapshot.
        let mut html = page("done", Some(200));
        html.html = Some(Default::default());
        assert!(rechecked(&html));
        assert!(!rechecked(&page("done", Some(404))));
        assert!(!rechecked(&page("done", Some(301))));
        // A single failed crawl never marks anything fixed.
        assert!(!rechecked(&page("done", Some(503))));
        assert!(!rechecked(&page("done", Some(500))));
        assert!(!rechecked(&page("done", Some(429))));
        assert!(!rechecked(&page("failed", None)));
        assert!(!rechecked(&page("done", None)));
        assert!(!rechecked(&page("skipped", Some(200))));
    }
}
