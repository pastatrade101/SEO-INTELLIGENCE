//! Google Search Console jobs.
//!
//! - `google.connect`: exchanges the authorization code stored by the API's
//!   OAuth callback (PKCE), stores the encrypted refresh token and lists the
//!   account's Search Console properties.
//! - `google.refresh_sites`: re-lists the properties.
//! - `gsc.sync`: incremental sync of one property's final data, then
//!   opportunity detection.
//!
//! Access tokens live only in memory for the duration of one job. Errors
//! stored for people to read never contain tokens.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{Duration as Days, NaiveDate, Utc};
use seo_core::Secret;
use seo_db::search::{self as store, GroupBy, MetricRow, MetricTable};
use seo_google::insights::{self, DeviceStat, Metric, PageStat, QueryPageStat};
use seo_google::{GoogleClient, GoogleError, SaRow, SearchAnalyticsRequest};
use seo_job_engine::{JobContext, JobError, JobHandler, NewJob};
use serde_json::{json, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{db_err, Deps};

pub use seo_google::jobs::{CONNECT, REFRESH_SITES, SYNC};

/// Search Console's final data usually lags two to three days.
pub const DATA_LAG_DAYS: i64 = 3;
/// Days re-fetched before `synced_through` on each sync, in case Google
/// finalised them late.
pub const REFETCH_DAYS: i64 = 3;
/// Days per request window.
const WINDOW_DAYS: i64 = 30;
/// Cap on page+query rows per window (Search Console itself truncates
/// long-tail rows; this bounds storage further).
const MAX_QUERY_ROWS: usize = 100_000;
/// Length of the period compared for opportunities.
pub const OPPORTUNITY_PERIOD_DAYS: i64 = 28;

fn payload_id(ctx: &JobContext, key: &str) -> Result<Uuid, JobError> {
    ctx.job
        .payload
        .get(key)
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| JobError::Permanent(format!("missing {key}")))
}

fn client(deps: &Deps) -> Result<&GoogleClient, JobError> {
    deps.google.as_deref().ok_or_else(|| {
        JobError::Permanent("Google integration is not configured on this server".into())
    })
}

fn decrypt(
    deps: &Deps,
    key_id: Option<&str>,
    ct: Option<&[u8]>,
    aad: Uuid,
) -> Result<String, String> {
    let (Some(kid), Some(ct)) = (key_id, ct) else {
        return Err("credential missing".into());
    };
    let key = deps.keys.get(kid).ok_or("encryption key not available")?;
    let plain = seo_security::decrypt(key.key.expose(), ct, aad.as_bytes())
        .map_err(|_| "credential cannot be decrypted")?;
    String::from_utf8(plain).map_err(|_| "credential is not valid text".into())
}

fn sites_json(sites: &[seo_google::SiteEntry]) -> Value {
    Value::Array(
        sites
            .iter()
            .map(|s| json!({"site_url": s.site_url, "permission_level": s.permission_level}))
            .collect(),
    )
}

/// Records a Google error on the connection where a person must act, and
/// maps it to a job outcome.
async fn connection_error(conn: &mut PgConnection, id: Uuid, e: GoogleError) -> JobError {
    match &e {
        GoogleError::Reauth(_) => {
            let _ = store::set_connection_problem(
                conn,
                id,
                "needs_reauth",
                "Google no longer accepts this authorization (revoked or expired). Connect the account again.",
            )
            .await;
            JobError::Permanent(e.to_string())
        }
        e if e.is_retryable() => JobError::Retryable(e.to_string()),
        _ => JobError::Permanent(e.to_string()),
    }
}

pub struct Connect {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for Connect {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let id = payload_id(ctx, "connection_id")?;
        let google = client(&self.deps)?;
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let sec = store::connection_secrets(&mut conn, id)
            .await
            .map_err(db_err)?;
        if sec.status != "pending" {
            return Ok(json!({"skipped": format!("connection is {}", sec.status)}));
        }
        let kid = sec.encryption_key_id.as_deref();
        let secrets = decrypt(&self.deps, kid, sec.code_ciphertext.as_deref(), id).and_then(|c| {
            decrypt(&self.deps, kid, sec.verifier_ciphertext.as_deref(), id).map(|v| (c, v))
        });
        let (code, verifier) = match secrets {
            Ok(x) => x,
            Err(e) => {
                store::set_connection_problem(&mut conn, id, "failed", &e)
                    .await
                    .map_err(db_err)?;
                return Err(JobError::Permanent(e));
            }
        };
        let tokens = match google.exchange_code(&code, &verifier).await {
            Ok(t) => t,
            Err(e) if e.is_retryable() => return Err(JobError::Retryable(e.to_string())),
            Err(e) => {
                let msg = format!("Google did not accept the authorization: {e}");
                store::set_connection_problem(&mut conn, id, "failed", &msg)
                    .await
                    .map_err(db_err)?;
                return Err(JobError::Permanent(msg));
            }
        };
        let scopes: Vec<String> = tokens
            .scope
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let problem = if tokens.refresh_token.is_none() {
            Some("Google did not return a refresh token. Remove this app's access in your Google account settings, then connect again.")
        } else if !scopes.iter().any(|s| s == seo_google::SCOPE_SEARCH_CONSOLE) {
            Some("Search Console access was not granted. Connect again and allow Search Console access.")
        } else {
            None
        };
        if let Some(p) = problem {
            store::set_connection_problem(&mut conn, id, "failed", p)
                .await
                .map_err(db_err)?;
            return Err(JobError::Permanent(p.into()));
        }
        let refresh = tokens
            .refresh_token
            .as_ref()
            .map(Secret::expose)
            .cloned()
            .unwrap_or_default();
        let key = &self.deps.keys.current;
        let ct = seo_security::encrypt(key.key.expose(), refresh.as_bytes(), id.as_bytes())
            .map_err(|_| JobError::Permanent("encryption failed".into()))?;
        store::activate_connection(&mut conn, id, &ct, &key.id, &scopes)
            .await
            .map_err(db_err)?;

        let sites = match google.list_sites(&tokens.access_token).await {
            Ok(s) => s,
            Err(e) => return Err(connection_error(&mut conn, id, e).await),
        };
        store::set_available_sites(&mut conn, id, &sites_json(&sites))
            .await
            .map_err(db_err)?;
        Ok(json!({"status": "active", "sites": sites.len()}))
    }
}

/// A fresh access token for a connection, recording re-authorization needs.
async fn access_token(
    deps: &Deps,
    conn: &mut PgConnection,
    connection_id: Uuid,
) -> Result<Secret<String>, JobError> {
    let google = client(deps)?;
    let sec = store::connection_secrets(conn, connection_id)
        .await
        .map_err(db_err)?;
    if sec.status != "active" {
        return Err(JobError::Permanent(format!(
            "Google connection is {}",
            sec.status
        )));
    }
    let refresh = decrypt(
        deps,
        sec.encryption_key_id.as_deref(),
        sec.refresh_token_ciphertext.as_deref(),
        connection_id,
    )
    .map_err(JobError::Permanent)?;
    match google.access_token(&refresh).await {
        Ok(t) => Ok(t),
        Err(e) => Err(connection_error(conn, connection_id, e).await),
    }
}

pub struct RefreshSites {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for RefreshSites {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let id = payload_id(ctx, "connection_id")?;
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let token = access_token(&self.deps, &mut conn, id).await?;
        let sites = match client(&self.deps)?.list_sites(&token).await {
            Ok(s) => s,
            Err(e) => return Err(connection_error(&mut conn, id, e).await),
        };
        store::set_available_sites(&mut conn, id, &sites_json(&sites))
            .await
            .map_err(db_err)?;
        Ok(json!({"sites": sites.len()}))
    }
}

pub fn sync_job(org: Uuid, property_id: Uuid, reason: &str) -> NewJob {
    NewJob::new(
        Some(org),
        SYNC,
        json!({"property_id": property_id, "reason": reason}),
    )
    .idempotency_key(format!(
        "gsc-sync:{property_id}:{}",
        Utc::now().format("%Y%m%d%H")
    ))
    .max_attempts(4)
}

pub struct Sync {
    pub deps: Arc<Deps>,
}

/// The date range a sync should fetch, or `None` when nothing new can be final yet.
pub fn sync_range(
    today: NaiveDate,
    synced_through: Option<NaiveDate>,
    history_days: i64,
) -> Option<(NaiveDate, NaiveDate)> {
    let end = today - Days::days(DATA_LAG_DAYS);
    let earliest = end - Days::days(history_days - 1);
    let start = match synced_through {
        Some(d) => (d - Days::days(REFETCH_DAYS - 1)).max(earliest),
        None => earliest,
    };
    (start <= end).then_some((start, end))
}

fn metric_rows(rows: &[SaRow], f: impl Fn(&SaRow, &mut MetricRow) -> Option<()>) -> Vec<MetricRow> {
    rows.iter()
        .filter_map(|r| {
            let date = NaiveDate::parse_from_str(r.keys.first()?, "%Y-%m-%d").ok()?;
            let mut m = MetricRow {
                date,
                clicks: r.clicks.round() as i64,
                impressions: r.impressions.round() as i64,
                position_sum: r.position * r.impressions,
                ..MetricRow::default()
            };
            f(r, &mut m)?;
            Some(m)
        })
        .collect()
}

#[derive(Default)]
struct SyncCounts {
    rows: i64,
    calls: u32,
    warnings: Vec<String>,
    query_rows_capped: bool,
    latest: Option<NaiveDate>,
}

async fn fetch_window(
    google: &GoogleClient,
    token: &Secret<String>,
    site: &str,
    from: NaiveDate,
    to: NaiveDate,
    counts: &mut SyncCounts,
) -> Result<Vec<(MetricTable, Option<&'static str>, Vec<MetricRow>)>, GoogleError> {
    let mut out = Vec::new();
    let req = |dims: Vec<&'static str>| SearchAnalyticsRequest::new(from, to, dims);

    let (daily, n) = google
        .search_analytics_all(token, site, &req(vec!["date"]), 1000)
        .await?;
    counts.calls += n;
    let daily = metric_rows(&daily, |_, _| Some(()));
    counts.latest = counts.latest.max(daily.iter().map(|r| r.date).max());
    out.push((MetricTable::Daily, None, daily));

    let (pages, n) = google
        .search_analytics_all(token, site, &req(vec!["date", "page"]), MAX_QUERY_ROWS)
        .await?;
    counts.calls += n;
    out.push((
        MetricTable::Page,
        None,
        metric_rows(&pages, |r, m| {
            m.page = Some(r.keys.get(1)?.clone());
            Some(())
        }),
    ));

    let (queries, n) = google
        .search_analytics_all(
            token,
            site,
            &req(vec!["date", "page", "query"]),
            MAX_QUERY_ROWS,
        )
        .await?;
    counts.calls += n;
    if queries.len() >= MAX_QUERY_ROWS {
        counts.query_rows_capped = true;
    }
    out.push((
        MetricTable::Query,
        None,
        metric_rows(&queries, |r, m| {
            m.page = Some(r.keys.get(1)?.clone());
            m.query = Some(r.keys.get(2)?.clone());
            Some(())
        }),
    ));

    for dim in ["country", "device", "searchAppearance"] {
        match google
            .search_analytics_all(token, site, &req(vec!["date", dim]), 50_000)
            .await
        {
            Ok((rows, n)) => {
                counts.calls += n;
                out.push((
                    MetricTable::Dimension,
                    Some(dim),
                    metric_rows(&rows, |r, m| {
                        m.key = Some(r.keys.get(1)?.clone());
                        Some(())
                    }),
                ));
            }
            // Not every property/request supports every grouping; keep the rest.
            Err(GoogleError::Permanent(e)) => counts.warnings.push(format!("{dim}: {e}")),
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

#[async_trait]
impl JobHandler for Sync {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let property_id = payload_id(ctx, "property_id")?;
        let google = client(&self.deps)?;
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let prop = match store::get_property(&mut conn, property_id).await {
            Ok(p) => p,
            Err(seo_db::DbError::NotFound) => {
                return Ok(json!({"skipped": "property no longer linked"}))
            }
            Err(e) => return Err(db_err(e)),
        };
        if store::has_running_sync(&mut conn, prop.id)
            .await
            .map_err(db_err)?
        {
            return Ok(json!({"skipped": "a sync is already running"}));
        }
        let range = sync_range(
            Utc::now().date_naive(),
            prop.synced_through,
            i64::from(prop.history_days),
        );
        let run = store::start_run(
            &mut conn,
            prop.organization_id,
            prop.id,
            range.map(|r| r.0),
            range.map(|r| r.1),
        )
        .await
        .map_err(db_err)?;

        let result = sync_property(&self.deps, google, &mut conn, &ctx.pool, &prop, range).await;
        match result {
            Ok(counts) => {
                let calls = i32::try_from(counts.calls).unwrap_or(i32::MAX);
                let warning = (!counts.warnings.is_empty()).then(|| counts.warnings.join("; "));
                store::finish_run(
                    &mut conn,
                    run,
                    "succeeded",
                    counts.rows,
                    calls,
                    warning.as_deref(),
                )
                .await
                .map_err(db_err)?;
                let opportunities =
                    detect_opportunities(&mut conn, prop.organization_id, prop.website_id, prop.id)
                        .await?;
                Ok(json!({
                    "rows": counts.rows, "api_calls": counts.calls, "latest_date": counts.latest,
                    "query_rows_capped": counts.query_rows_capped, "warnings": counts.warnings,
                    "opportunities": opportunities,
                }))
            }
            Err((counts, e)) => {
                let calls = i32::try_from(counts.calls).unwrap_or(i32::MAX);
                let msg = match &e {
                    GoogleError::Forbidden(_) => {
                        "The Google account no longer has access to this Search Console property."
                            .to_string()
                    }
                    e if e.is_retryable() => format!("{e} (will retry)"),
                    e => e.to_string(),
                };
                store::finish_run(&mut conn, run, "failed", counts.rows, calls, Some(&msg))
                    .await
                    .map_err(db_err)?;
                Err(connection_error(&mut conn, prop.connection_id, e).await)
            }
        }
    }
}

async fn sync_property(
    deps: &Deps,
    google: &GoogleClient,
    conn: &mut PgConnection,
    pool: &sqlx::PgPool,
    prop: &store::GscProperty,
    range: Option<(NaiveDate, NaiveDate)>,
) -> Result<SyncCounts, (SyncCounts, GoogleError)> {
    let mut counts = SyncCounts::default();
    let token = match access_token(deps, conn, prop.connection_id).await {
        Ok(t) => t,
        Err(JobError::Permanent(m)) => return Err((counts, GoogleError::Reauth(m))),
        Err(JobError::Retryable(m)) => return Err((counts, GoogleError::Transient(m))),
    };
    if let Some((start, end)) = range {
        let mut from = start;
        while from <= end {
            let to = (from + Days::days(WINDOW_DAYS - 1)).min(end);
            let tables =
                match fetch_window(google, &token, &prop.site_url, from, to, &mut counts).await {
                    Ok(t) => t,
                    Err(e) => return Err((counts, e)),
                };
            // One transaction per window: a window is stored completely or not at all.
            let stored = async {
                let mut tx = pool.begin().await?;
                let mut n = 0u64;
                for (table, dim, rows) in &tables {
                    n += store::replace_metrics(
                        &mut tx,
                        prop.organization_id,
                        prop.id,
                        *table,
                        *dim,
                        from,
                        to,
                        rows,
                    )
                    .await?;
                }
                tx.commit().await?;
                Ok::<u64, seo_db::DbError>(n)
            }
            .await;
            match stored {
                Ok(n) => counts.rows += i64::try_from(n).unwrap_or(i64::MAX),
                Err(e) => {
                    return Err((
                        counts,
                        GoogleError::Transient(format!("storing data failed: {e}")),
                    ))
                }
            }
            from = to + Days::days(1);
        }
        if let Some(latest) = counts.latest {
            if let Err(e) = store::set_synced_through(conn, prop.id, latest).await {
                return Err((counts, GoogleError::Transient(e.to_string())));
            }
        }
    }

    match google.list_sitemaps(&token, &prop.site_url).await {
        Ok(list) => {
            let rows: Vec<store::SitemapRow> = list.iter().filter_map(sitemap_row).collect();
            if let Err(e) =
                store::replace_sitemaps(conn, prop.organization_id, prop.id, &rows).await
            {
                counts.warnings.push(format!("sitemaps not stored: {e}"));
            }
            counts.calls += 1;
        }
        Err(e) if e.is_retryable() => counts.warnings.push(format!("sitemaps skipped: {e}")),
        Err(e) => counts.warnings.push(format!("sitemaps: {e}")),
    }
    Ok(counts)
}

fn sitemap_row(v: &Value) -> Option<store::SitemapRow> {
    let ts = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
    };
    let num = |k: &str| {
        v.get(k).and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        })
    };
    Some(store::SitemapRow {
        path: v.get("path")?.as_str()?.chars().take(2048).collect(),
        last_submitted: ts("lastSubmitted"),
        last_downloaded: ts("lastDownloaded"),
        is_pending: v.get("isPending").and_then(Value::as_bool),
        is_sitemaps_index: v.get("isSitemapsIndex").and_then(Value::as_bool),
        warnings: num("warnings"),
        errors: num("errors"),
        contents: v.get("contents").cloned().unwrap_or_else(|| json!([])),
    })
}

fn metric(c: i64, i: i64, p: f64) -> Metric {
    Metric {
        clicks: c as f64,
        impressions: i as f64,
        position_sum: p,
    }
}

/// Runs opportunity detection over the latest stored period and reconciles
/// the results. Returns a summary.
pub async fn detect_opportunities(
    conn: &mut PgConnection,
    org: Uuid,
    website_id: Uuid,
    property_id: Uuid,
) -> Result<Value, JobError> {
    let Some(latest) = store::latest_data_date(conn, property_id)
        .await
        .map_err(db_err)?
    else {
        return Ok(json!({"skipped": "no data yet"}));
    };
    let to = latest;
    let from = to - Days::days(OPPORTUNITY_PERIOD_DAYS - 1);
    let pto = from - Days::days(1);
    let pfrom = pto - Days::days(OPPORTUNITY_PERIOD_DAYS - 1);

    let pages = store::compare_by(conn, property_id, GroupBy::Page, from, to, pfrom, pto, 5000)
        .await
        .map_err(db_err)?;
    let qps = store::query_page_compare(conn, property_id, from, to, pfrom, pto, 20_000)
        .await
        .map_err(db_err)?;
    let devices = store::compare_by(
        conn,
        property_id,
        GroupBy::Dimension("device"),
        from,
        to,
        pfrom,
        pto,
        10,
    )
    .await
    .map_err(db_err)?;
    let input = insights::Input {
        current: (from, to),
        previous: (pfrom, pto),
        pages: pages
            .into_iter()
            .map(|r| PageStat {
                page: r.key,
                current: metric(r.clicks, r.impressions, r.position_sum),
                previous: metric(r.prev_clicks, r.prev_impressions, r.prev_position_sum),
            })
            .collect(),
        query_pages: qps
            .into_iter()
            .map(|r| QueryPageStat {
                query: r.query,
                page: r.page,
                current: metric(r.clicks, r.impressions, r.position_sum),
                previous: metric(r.prev_clicks, r.prev_impressions, r.prev_position_sum),
            })
            .collect(),
        devices: devices
            .into_iter()
            .map(|r| DeviceStat {
                device: r.key,
                current: metric(r.clicks, r.impressions, r.position_sum),
            })
            .collect(),
    };
    let found = insights::detect(&input);
    let items: Vec<store::OpportunityInput<'_>> = found
        .iter()
        .map(|c| store::OpportunityInput {
            kind: c.kind,
            fingerprint: &c.fingerprint,
            page: c.page.as_deref(),
            query: c.query.as_deref(),
            title: &c.title,
            recommendation: &c.recommendation,
            evidence: &c.evidence,
            score: c.score,
        })
        .collect();
    let (created, expired) =
        store::reconcile_opportunities(conn, org, website_id, (from, to), &items)
            .await
            .map_err(db_err)?;
    Ok(
        json!({"detected": found.len(), "new": created, "expired": expired, "period": {"start": from, "end": to}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap_or_default()
    }

    #[test]
    fn first_sync_covers_history_ending_at_the_data_lag() {
        assert_eq!(
            sync_range(d("2026-12-11"), None, 90),
            Some((d("2026-09-10"), d("2026-12-08")))
        );
    }

    #[test]
    fn incremental_sync_refetches_recent_days() {
        assert_eq!(
            sync_range(d("2026-12-11"), Some(d("2026-12-07")), 90),
            Some((d("2026-12-05"), d("2026-12-08")))
        );
        // Already up to date: still re-checks the last days.
        assert_eq!(
            sync_range(d("2026-12-11"), Some(d("2026-12-08")), 90),
            Some((d("2026-12-06"), d("2026-12-08")))
        );
    }
}
