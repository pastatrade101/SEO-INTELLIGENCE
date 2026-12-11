//! Google connections, Search Console properties, synchronized metrics and
//! search opportunities.
//!
//! Functions that take a [`TenantTx`] are for the API (row-level security
//! applies). Functions that take a `PgConnection` are for the worker, which
//! addresses rows by id.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};
use seo_core::PageRequest;

// ------------------------------------------------------------ oauth states

pub struct NewOAuthState<'a> {
    pub state_hash: &'a [u8],
    pub organization_id: Uuid,
    pub user_id: Uuid,
    pub label: &'a str,
    pub verifier_ciphertext: &'a [u8],
    pub encryption_key_id: &'a str,
    pub expires_at: DateTime<Utc>,
}

pub async fn insert_oauth_state(conn: &mut PgConnection, s: &NewOAuthState<'_>) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO google_oauth_states (state_hash, organization_id, user_id, label, verifier_ciphertext,
                                          encryption_key_id, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(s.state_hash)
    .bind(s.organization_id)
    .bind(s.user_id)
    .bind(s.label)
    .bind(s.verifier_ciphertext)
    .bind(s.encryption_key_id)
    .bind(s.expires_at)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, FromRow)]
pub struct OAuthState {
    pub state_hash: Vec<u8>,
    pub organization_id: Uuid,
    pub user_id: Uuid,
    pub label: String,
    pub verifier_ciphertext: Vec<u8>,
    pub encryption_key_id: String,
}

/// Consumes a state (single use). Expired states are deleted and not returned.
pub async fn take_oauth_state(
    conn: &mut PgConnection,
    state_hash: &[u8],
) -> DbResult<Option<OAuthState>> {
    let row: Option<(OAuthState, bool)> = sqlx::query_as::<_, (Vec<u8>, Uuid, Uuid, String, Vec<u8>, String, bool)>(
        "DELETE FROM google_oauth_states WHERE state_hash = $1
         RETURNING state_hash, organization_id, user_id, label, verifier_ciphertext, encryption_key_id,
                   expires_at > now()",
    )
    .bind(state_hash)
    .fetch_optional(conn)
    .await?
    .map(|(h, o, u, l, v, k, live)| {
        (
            OAuthState {
                state_hash: h,
                organization_id: o,
                user_id: u,
                label: l,
                verifier_ciphertext: v,
                encryption_key_id: k,
            },
            live,
        )
    });
    Ok(row.and_then(|(s, live)| live.then_some(s)))
}

pub async fn prune_oauth_states(conn: &mut PgConnection) -> DbResult<u64> {
    Ok(
        sqlx::query("DELETE FROM google_oauth_states WHERE expires_at < now()")
            .execute(conn)
            .await?
            .rows_affected(),
    )
}

// ------------------------------------------------------------- connections

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct GoogleConnection {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub label: String,
    /// `pending` (being verified), `active`, `needs_reauth` (Google no longer
    /// accepts the authorization; reconnect) or `failed`.
    pub status: String,
    pub scopes: Vec<String>,
    /// Search Console properties the Google account can read:
    /// `[{"site_url": ..., "permission_level": ...}]`.
    #[schema(value_type = Object)]
    pub available_sites: Value,
    pub sites_refreshed_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const CONN_COLS: &str =
    "id, organization_id, label, status, scopes, available_sites, sites_refreshed_at,
    last_error, created_by, created_at, updated_at";

pub struct NewConnection<'a> {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub label: &'a str,
    pub code_ciphertext: &'a [u8],
    pub verifier_ciphertext: &'a [u8],
    pub encryption_key_id: &'a str,
    pub created_by: Uuid,
}

pub async fn create_connection(
    conn: &mut PgConnection,
    c: &NewConnection<'_>,
) -> DbResult<GoogleConnection> {
    Ok(sqlx::query_as(&format!(
        "INSERT INTO google_connections (id, organization_id, label, code_ciphertext, verifier_ciphertext,
                                         encryption_key_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {CONN_COLS}"
    ))
    .bind(c.id)
    .bind(c.organization_id)
    .bind(c.label)
    .bind(c.code_ciphertext)
    .bind(c.verifier_ciphertext)
    .bind(c.encryption_key_id)
    .bind(c.created_by)
    .fetch_one(conn)
    .await?)
}

pub async fn list_connections(tx: &mut TenantTx) -> DbResult<Vec<GoogleConnection>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CONN_COLS} FROM google_connections ORDER BY id LIMIT 200"
    ))
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_connection(conn: &mut PgConnection, id: Uuid) -> DbResult<GoogleConnection> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CONN_COLS} FROM google_connections WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

pub async fn delete_connection(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM google_connections WHERE id = $1")
        .bind(id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(crate::DbError::NotFound);
    }
    Ok(())
}

/// Encrypted material of a connection (worker only).
#[derive(Debug, FromRow)]
pub struct ConnectionSecrets {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub status: String,
    pub code_ciphertext: Option<Vec<u8>>,
    pub verifier_ciphertext: Option<Vec<u8>>,
    pub refresh_token_ciphertext: Option<Vec<u8>>,
    pub encryption_key_id: Option<String>,
}

pub async fn connection_secrets(conn: &mut PgConnection, id: Uuid) -> DbResult<ConnectionSecrets> {
    Ok(sqlx::query_as(
        "SELECT id, organization_id, status, code_ciphertext, verifier_ciphertext, refresh_token_ciphertext,
                encryption_key_id
         FROM google_connections WHERE id = $1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Code exchanged: store the refresh token, forget the code and verifier.
pub async fn activate_connection(
    conn: &mut PgConnection,
    id: Uuid,
    refresh_ciphertext: &[u8],
    key_id: &str,
    scopes: &[String],
) -> DbResult<()> {
    sqlx::query(
        "UPDATE google_connections
         SET status = 'active', refresh_token_ciphertext = $2, encryption_key_id = $3, scopes = $4,
             code_ciphertext = NULL, verifier_ciphertext = NULL, last_error = NULL
         WHERE id = $1",
    )
    .bind(id)
    .bind(refresh_ciphertext)
    .bind(key_id)
    .bind(scopes)
    .execute(conn)
    .await?;
    Ok(())
}

/// Marks a connection failed or needing re-authorization. Pending codes are
/// discarded (they are single-use and short-lived at Google).
pub async fn set_connection_problem(
    conn: &mut PgConnection,
    id: Uuid,
    status: &str,
    error: &str,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE google_connections SET status = $2, last_error = $3, code_ciphertext = NULL,
                verifier_ciphertext = NULL
         WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(error)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn set_available_sites(conn: &mut PgConnection, id: Uuid, sites: &Value) -> DbResult<()> {
    sqlx::query("UPDATE google_connections SET available_sites = $2, sites_refreshed_at = now() WHERE id = $1")
        .bind(id)
        .bind(sites)
        .execute(conn)
        .await?;
    Ok(())
}

// ------------------------------------------------------------- properties

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct GscProperty {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Uuid,
    pub connection_id: Uuid,
    pub site_url: String,
    pub sync_enabled: bool,
    pub history_days: i32,
    /// Last date (inclusive) for which final data is stored.
    pub synced_through: Option<NaiveDate>,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_sync_status: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const PROP_COLS: &str =
    "id, organization_id, website_id, connection_id, site_url, sync_enabled, history_days,
    synced_through, last_sync_at, last_sync_status, created_at, updated_at";

/// Links a website to a property. Changing the property or connection
/// discards previously synced data, which belongs to the old property.
pub async fn upsert_property(
    tx: &mut TenantTx,
    website_id: Uuid,
    connection_id: Uuid,
    site_url: &str,
    history_days: i32,
    sync_enabled: bool,
) -> DbResult<GscProperty> {
    let org = tx.org_id();
    sqlx::query(
        "DELETE FROM gsc_properties WHERE website_id = $1 AND (site_url <> $2 OR connection_id <> $3)",
    )
    .bind(website_id)
    .bind(site_url)
    .bind(connection_id)
    .execute(tx.conn())
    .await?;
    Ok(sqlx::query_as(&format!(
        "INSERT INTO gsc_properties (id, organization_id, website_id, connection_id, site_url, history_days, sync_enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (website_id) DO UPDATE SET history_days = EXCLUDED.history_days,
                                                sync_enabled = EXCLUDED.sync_enabled
         RETURNING {PROP_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(website_id)
    .bind(connection_id)
    .bind(site_url)
    .bind(history_days)
    .bind(sync_enabled)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn property_for_website(
    conn: &mut PgConnection,
    website_id: Uuid,
) -> DbResult<Option<GscProperty>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {PROP_COLS} FROM gsc_properties WHERE website_id = $1"
    ))
    .bind(website_id)
    .fetch_optional(conn)
    .await?)
}

pub async fn get_property(conn: &mut PgConnection, id: Uuid) -> DbResult<GscProperty> {
    Ok(sqlx::query_as(&format!(
        "SELECT {PROP_COLS} FROM gsc_properties WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

pub async fn delete_property(tx: &mut TenantTx, website_id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM gsc_properties WHERE website_id = $1")
        .bind(website_id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(crate::DbError::NotFound);
    }
    Ok(())
}

/// Properties due for their daily sync: enabled, connection active, no
/// sync in the last 20 hours and none running. Returns (property, org).
pub async fn due_syncs(conn: &mut PgConnection, limit: i64) -> DbResult<Vec<(Uuid, Uuid)>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.organization_id FROM gsc_properties p
         JOIN google_connections c ON c.id = p.connection_id
         JOIN websites w ON w.id = p.website_id
         WHERE p.sync_enabled AND c.status = 'active' AND w.archived_at IS NULL
           AND (p.last_sync_at IS NULL OR p.last_sync_at < now() - interval '20 hours')
           AND NOT EXISTS (SELECT 1 FROM gsc_sync_runs r WHERE r.property_id = p.id AND r.status = 'running'
                           AND r.started_at > now() - interval '2 hours')
         ORDER BY p.last_sync_at NULLS FIRST LIMIT $1",
    )
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

// --------------------------------------------------------------- sync runs

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct SyncRun {
    pub id: Uuid,
    pub property_id: Uuid,
    /// `running`, `succeeded` or `failed`.
    pub status: String,
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub rows_stored: i64,
    pub api_calls: i32,
    pub error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub async fn start_run(
    conn: &mut PgConnection,
    org: Uuid,
    property_id: Uuid,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> DbResult<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO gsc_sync_runs (id, organization_id, property_id, date_from, date_to) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(org)
    .bind(property_id)
    .bind(from)
    .bind(to)
    .execute(conn)
    .await?;
    Ok(id)
}

pub async fn finish_run(
    conn: &mut PgConnection,
    run_id: Uuid,
    status: &str,
    rows: i64,
    calls: i32,
    error: Option<&str>,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE gsc_sync_runs SET status = $2, rows_stored = $3, api_calls = $4, error = $5, finished_at = now()
         WHERE id = $1",
    )
    .bind(run_id)
    .bind(status)
    .bind(rows)
    .bind(calls)
    .bind(error)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE gsc_properties SET last_sync_at = now(), last_sync_status = $2
         WHERE id = (SELECT property_id FROM gsc_sync_runs WHERE id = $1)",
    )
    .bind(run_id)
    .bind(status)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn set_synced_through(
    conn: &mut PgConnection,
    property_id: Uuid,
    date: NaiveDate,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE gsc_properties SET synced_through = GREATEST(synced_through, $2) WHERE id = $1",
    )
    .bind(property_id)
    .bind(date)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn list_runs(tx: &mut TenantTx, property_id: Uuid, limit: i64) -> DbResult<Vec<SyncRun>> {
    Ok(sqlx::query_as(
        "SELECT id, property_id, status, date_from, date_to, rows_stored, api_calls, error, started_at, finished_at
         FROM gsc_sync_runs WHERE property_id = $1 ORDER BY started_at DESC, id DESC LIMIT $2",
    )
    .bind(property_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn has_running_sync(conn: &mut PgConnection, property_id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM gsc_sync_runs WHERE property_id = $1 AND status = 'running'
                        AND started_at > now() - interval '2 hours')",
    )
    .bind(property_id)
    .fetch_one(conn)
    .await?)
}

// ------------------------------------------------------------- metric rows

/// One stored metric row. Which of `page`, `query`, `dimension`/`key` are
/// used depends on the table.
#[derive(Debug, Clone, Default)]
pub struct MetricRow {
    pub date: NaiveDate,
    pub page: Option<String>,
    pub query: Option<String>,
    pub dimension: Option<String>,
    pub key: Option<String>,
    pub clicks: i64,
    pub impressions: i64,
    pub position_sum: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricTable {
    Daily,
    Page,
    Query,
    Dimension,
}

/// Replaces all rows of a table for `[from, to]` (and, for the dimension
/// table, one dimension) with `rows`, so re-syncing a range never duplicates.
#[allow(clippy::too_many_arguments)]
pub async fn replace_metrics(
    conn: &mut PgConnection,
    org: Uuid,
    property_id: Uuid,
    table: MetricTable,
    dimension: Option<&str>,
    from: NaiveDate,
    to: NaiveDate,
    rows: &[MetricRow],
) -> DbResult<u64> {
    let name = match table {
        MetricTable::Daily => "gsc_daily",
        MetricTable::Page => "gsc_page_daily",
        MetricTable::Query => "gsc_query_daily",
        MetricTable::Dimension => "gsc_dimension_daily",
    };
    let dim = dimension.unwrap_or_default();
    if table == MetricTable::Dimension {
        sqlx::query(
            "DELETE FROM gsc_dimension_daily WHERE property_id = $1 AND date BETWEEN $2 AND $3 AND dimension = $4",
        )
        .bind(property_id)
        .bind(from)
        .bind(to)
        .bind(dim)
        .execute(&mut *conn)
        .await?;
    } else {
        sqlx::query(&format!(
            "DELETE FROM {name} WHERE property_id = $1 AND date BETWEEN $2 AND $3"
        ))
        .bind(property_id)
        .bind(from)
        .bind(to)
        .execute(&mut *conn)
        .await?;
    }

    let mut stored = 0;
    for chunk in rows.chunks(5000) {
        let dates: Vec<NaiveDate> = chunk.iter().map(|r| r.date).collect();
        let clicks: Vec<i64> = chunk.iter().map(|r| r.clicks).collect();
        let impressions: Vec<i64> = chunk.iter().map(|r| r.impressions).collect();
        let pos: Vec<f64> = chunk.iter().map(|r| r.position_sum).collect();
        let text = |f: fn(&MetricRow) -> &Option<String>| -> Vec<String> {
            chunk
                .iter()
                .map(|r| f(r).clone().unwrap_or_default())
                .collect()
        };
        let q = match table {
            MetricTable::Daily => sqlx::query(
                "INSERT INTO gsc_daily (organization_id, property_id, date, clicks, impressions, position_sum)
                 SELECT $1, $2, d, c, i, p
                 FROM UNNEST($3::date[], $4::bigint[], $5::bigint[], $6::float8[]) AS t(d, c, i, p)",
            ),
            MetricTable::Page => sqlx::query(
                "INSERT INTO gsc_page_daily (organization_id, property_id, date, clicks, impressions, position_sum, page)
                 SELECT $1, $2, d, c, i, p, pg
                 FROM UNNEST($3::date[], $4::bigint[], $5::bigint[], $6::float8[], $7::text[]) AS t(d, c, i, p, pg)",
            ),
            MetricTable::Query => sqlx::query(
                "INSERT INTO gsc_query_daily (organization_id, property_id, date, clicks, impressions, position_sum, page, query)
                 SELECT $1, $2, d, c, i, p, pg, q
                 FROM UNNEST($3::date[], $4::bigint[], $5::bigint[], $6::float8[], $7::text[], $8::text[])
                      AS t(d, c, i, p, pg, q)
                 ON CONFLICT (property_id, date, page, query) DO UPDATE
                   SET clicks = gsc_query_daily.clicks + EXCLUDED.clicks,
                       impressions = gsc_query_daily.impressions + EXCLUDED.impressions,
                       position_sum = gsc_query_daily.position_sum + EXCLUDED.position_sum",
            ),
            MetricTable::Dimension => sqlx::query(
                "INSERT INTO gsc_dimension_daily (organization_id, property_id, date, clicks, impressions, position_sum, key, dimension)
                 SELECT $1, $2, d, c, i, p, k, $8
                 FROM UNNEST($3::date[], $4::bigint[], $5::bigint[], $6::float8[], $7::text[]) AS t(d, c, i, p, k)",
            ),
        }
        .bind(org)
        .bind(property_id)
        .bind(&dates)
        .bind(&clicks)
        .bind(&impressions)
        .bind(&pos);
        let q = match table {
            MetricTable::Daily => q,
            MetricTable::Page => q.bind(text(|r| &r.page)),
            MetricTable::Query => q.bind(text(|r| &r.page)).bind(text(|r| &r.query)),
            MetricTable::Dimension => q.bind(text(|r| &r.key)).bind(dim),
        };
        stored += q.execute(&mut *conn).await?.rows_affected();
    }
    Ok(stored)
}

#[derive(Debug, Clone)]
pub struct SitemapRow {
    pub path: String,
    pub last_submitted: Option<DateTime<Utc>>,
    pub last_downloaded: Option<DateTime<Utc>>,
    pub is_pending: Option<bool>,
    pub is_sitemaps_index: Option<bool>,
    pub warnings: Option<i64>,
    pub errors: Option<i64>,
    pub contents: Value,
}

pub async fn replace_sitemaps(
    conn: &mut PgConnection,
    org: Uuid,
    property_id: Uuid,
    rows: &[SitemapRow],
) -> DbResult<()> {
    sqlx::query("DELETE FROM gsc_sitemaps WHERE property_id = $1")
        .bind(property_id)
        .execute(&mut *conn)
        .await?;
    for r in rows.iter().take(1000) {
        sqlx::query(
            "INSERT INTO gsc_sitemaps (organization_id, property_id, path, last_submitted, last_downloaded, is_pending,
                                       is_sitemaps_index, warnings, errors, contents)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT DO NOTHING",
        )
        .bind(org)
        .bind(property_id)
        .bind(&r.path)
        .bind(r.last_submitted)
        .bind(r.last_downloaded)
        .bind(r.is_pending)
        .bind(r.is_sitemaps_index)
        .bind(r.warnings)
        .bind(r.errors)
        .bind(&r.contents)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct GscSitemap {
    pub path: String,
    pub last_submitted: Option<DateTime<Utc>>,
    pub last_downloaded: Option<DateTime<Utc>>,
    pub is_pending: Option<bool>,
    pub is_sitemaps_index: Option<bool>,
    pub warnings: Option<i64>,
    pub errors: Option<i64>,
    #[schema(value_type = Object)]
    pub contents: Value,
    pub fetched_at: DateTime<Utc>,
}

pub async fn list_sitemaps(tx: &mut TenantTx, property_id: Uuid) -> DbResult<Vec<GscSitemap>> {
    Ok(sqlx::query_as(
        "SELECT path, last_submitted, last_downloaded, is_pending, is_sitemaps_index, warnings, errors, contents, fetched_at
         FROM gsc_sitemaps WHERE property_id = $1 ORDER BY path LIMIT 1000",
    )
    .bind(property_id)
    .fetch_all(tx.conn())
    .await?)
}

// ------------------------------------------------------------ aggregations

/// Summed metrics; position is recomputed as Σ(position × impressions) / Σ impressions.
#[derive(Debug, Clone, Copy, Default, Serialize, FromRow, ToSchema)]
pub struct Totals {
    pub clicks: i64,
    pub impressions: i64,
    pub position_sum: f64,
}

impl Totals {
    pub fn ctr(&self) -> Option<f64> {
        (self.impressions > 0).then(|| self.clicks as f64 / self.impressions as f64)
    }
    pub fn position(&self) -> Option<f64> {
        (self.impressions > 0).then(|| self.position_sum / self.impressions as f64)
    }
}

pub async fn totals(
    conn: &mut PgConnection,
    property_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> DbResult<Totals> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(SUM(clicks), 0)::bigint AS clicks, COALESCE(SUM(impressions), 0)::bigint AS impressions,
                COALESCE(SUM(position_sum), 0)::float8 AS position_sum
         FROM gsc_daily WHERE property_id = $1 AND date BETWEEN $2 AND $3",
    )
    .bind(property_id)
    .bind(from)
    .bind(to)
    .fetch_one(conn)
    .await?)
}

#[derive(Debug, Clone, FromRow)]
pub struct DayTotals {
    pub date: NaiveDate,
    pub clicks: i64,
    pub impressions: i64,
    pub position_sum: f64,
}

pub async fn daily_series(
    conn: &mut PgConnection,
    property_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> DbResult<Vec<DayTotals>> {
    Ok(sqlx::query_as(
        "SELECT date, clicks, impressions, position_sum FROM gsc_daily
         WHERE property_id = $1 AND date BETWEEN $2 AND $3 ORDER BY date",
    )
    .bind(property_id)
    .bind(from)
    .bind(to)
    .fetch_all(conn)
    .await?)
}

/// Metrics for one key (page, query, country...) in the current and the
/// previous period.
#[derive(Debug, Clone, FromRow)]
pub struct KeyCompare {
    pub key: String,
    pub clicks: i64,
    pub impressions: i64,
    pub position_sum: f64,
    pub prev_clicks: i64,
    pub prev_impressions: i64,
    pub prev_position_sum: f64,
}

/// What to group by in [`compare_by`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Page,
    Query,
    Dimension(&'static str),
}

/// Top keys by current clicks (then impressions), with the previous period
/// for comparison. `[from, to]` is the current period and `[pfrom, pto]` the previous.
#[allow(clippy::too_many_arguments)]
pub async fn compare_by(
    conn: &mut PgConnection,
    property_id: Uuid,
    group: GroupBy,
    from: NaiveDate,
    to: NaiveDate,
    pfrom: NaiveDate,
    pto: NaiveDate,
    limit: i64,
) -> DbResult<Vec<KeyCompare>> {
    let (table, col, dim_filter) = match group {
        GroupBy::Page => ("gsc_page_daily", "page", ""),
        GroupBy::Query => ("gsc_query_daily", "query", ""),
        GroupBy::Dimension(_) => ("gsc_dimension_daily", "key", "AND dimension = $7"),
    };
    let sql = format!(
        "SELECT {col} AS key,
            COALESCE(SUM(clicks) FILTER (WHERE date BETWEEN $2 AND $3), 0)::bigint AS clicks,
            COALESCE(SUM(impressions) FILTER (WHERE date BETWEEN $2 AND $3), 0)::bigint AS impressions,
            COALESCE(SUM(position_sum) FILTER (WHERE date BETWEEN $2 AND $3), 0)::float8 AS position_sum,
            COALESCE(SUM(clicks) FILTER (WHERE date BETWEEN $4 AND $5), 0)::bigint AS prev_clicks,
            COALESCE(SUM(impressions) FILTER (WHERE date BETWEEN $4 AND $5), 0)::bigint AS prev_impressions,
            COALESCE(SUM(position_sum) FILTER (WHERE date BETWEEN $4 AND $5), 0)::float8 AS prev_position_sum
         FROM {table}
         WHERE property_id = $1 AND (date BETWEEN $2 AND $3 OR date BETWEEN $4 AND $5) {dim_filter}
         GROUP BY {col}
         ORDER BY 2 DESC, 3 DESC, 5 DESC, {col} LIMIT $6"
    );
    let q = sqlx::query_as(&sql)
        .bind(property_id)
        .bind(from)
        .bind(to)
        .bind(pfrom)
        .bind(pto)
        .bind(limit);
    let q = match group {
        GroupBy::Dimension(d) => q.bind(d),
        _ => q,
    };
    Ok(q.fetch_all(conn).await?)
}

/// Query/page pairs for both periods (for opportunity detection), limited
/// to pairs with some impressions in either period.
#[derive(Debug, Clone, FromRow)]
pub struct QueryPageCompare {
    pub query: String,
    pub page: String,
    pub clicks: i64,
    pub impressions: i64,
    pub position_sum: f64,
    pub prev_clicks: i64,
    pub prev_impressions: i64,
    pub prev_position_sum: f64,
}

pub async fn query_page_compare(
    conn: &mut PgConnection,
    property_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    pfrom: NaiveDate,
    pto: NaiveDate,
    limit: i64,
) -> DbResult<Vec<QueryPageCompare>> {
    Ok(sqlx::query_as(
        "SELECT query, page,
            COALESCE(SUM(clicks) FILTER (WHERE date BETWEEN $2 AND $3), 0)::bigint AS clicks,
            COALESCE(SUM(impressions) FILTER (WHERE date BETWEEN $2 AND $3), 0)::bigint AS impressions,
            COALESCE(SUM(position_sum) FILTER (WHERE date BETWEEN $2 AND $3), 0)::float8 AS position_sum,
            COALESCE(SUM(clicks) FILTER (WHERE date BETWEEN $4 AND $5), 0)::bigint AS prev_clicks,
            COALESCE(SUM(impressions) FILTER (WHERE date BETWEEN $4 AND $5), 0)::bigint AS prev_impressions,
            COALESCE(SUM(position_sum) FILTER (WHERE date BETWEEN $4 AND $5), 0)::float8 AS prev_position_sum
         FROM gsc_query_daily
         WHERE property_id = $1 AND (date BETWEEN $2 AND $3 OR date BETWEEN $4 AND $5)
         GROUP BY query, page
         ORDER BY 4 DESC, query, page LIMIT $6",
    )
    .bind(property_id)
    .bind(from)
    .bind(to)
    .bind(pfrom)
    .bind(pto)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

pub async fn latest_data_date(
    conn: &mut PgConnection,
    property_id: Uuid,
) -> DbResult<Option<NaiveDate>> {
    Ok(
        sqlx::query_scalar("SELECT MAX(date) FROM gsc_daily WHERE property_id = $1")
            .bind(property_id)
            .fetch_one(conn)
            .await?,
    )
}

// ---------------------------------------------------------- opportunities

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct SearchOpportunity {
    pub id: Uuid,
    pub website_id: Uuid,
    /// `low_ctr`, `near_first_page`, `declining_page`, `emerging_query`,
    /// `cannibalization`, `content_refresh` or `device_gap`.
    pub kind: String,
    pub page: Option<String>,
    pub query: Option<String>,
    pub title: String,
    pub recommendation: String,
    /// Observed numbers, the comparison baseline, and `score_basis`.
    #[schema(value_type = Object)]
    pub evidence: Value,
    pub score: f64,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    /// `open`, `dismissed`, `done` or `expired` (no longer detected).
    pub status: String,
    pub first_detected_at: DateTime<Utc>,
    pub last_detected_at: DateTime<Utc>,
}

const OPP_COLS: &str = "id, website_id, kind, page, query, title, recommendation, evidence, score,
    period_start, period_end, status, first_detected_at, last_detected_at";

pub struct OpportunityInput<'a> {
    pub kind: &'a str,
    pub fingerprint: &'a str,
    pub page: Option<&'a str>,
    pub query: Option<&'a str>,
    pub title: &'a str,
    pub recommendation: &'a str,
    pub evidence: &'a Value,
    pub score: f64,
}

/// Stores this run's detections. Open suggestions no longer detected
/// become `expired`; expired ones detected again reopen; dismissed and done
/// ones keep their status (with refreshed evidence). Returns (new, expired).
pub async fn reconcile_opportunities(
    conn: &mut PgConnection,
    org: Uuid,
    website_id: Uuid,
    period: (NaiveDate, NaiveDate),
    items: &[OpportunityInput<'_>],
) -> DbResult<(u64, u64)> {
    let mut created = 0;
    let mut seen: Vec<String> = Vec::with_capacity(items.len());
    for it in items {
        let inserted: bool = sqlx::query_scalar(
            "INSERT INTO search_opportunities (id, organization_id, website_id, kind, fingerprint, page, query, title,
                                               recommendation, evidence, score, period_start, period_end)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
             ON CONFLICT (website_id, kind, fingerprint) DO UPDATE SET
                page = EXCLUDED.page, query = EXCLUDED.query, title = EXCLUDED.title,
                recommendation = EXCLUDED.recommendation, evidence = EXCLUDED.evidence, score = EXCLUDED.score,
                period_start = EXCLUDED.period_start, period_end = EXCLUDED.period_end, last_detected_at = now(),
                status = CASE WHEN search_opportunities.status = 'expired' THEN 'open' ELSE search_opportunities.status END
             RETURNING (xmax = 0)",
        )
        .bind(Uuid::now_v7())
        .bind(org)
        .bind(website_id)
        .bind(it.kind)
        .bind(it.fingerprint)
        .bind(it.page)
        .bind(it.query)
        .bind(it.title)
        .bind(it.recommendation)
        .bind(it.evidence)
        .bind(it.score)
        .bind(period.0)
        .bind(period.1)
        .fetch_one(&mut *conn)
        .await?;
        if inserted {
            created += 1;
        }
        seen.push(format!("{}\u{1}{}", it.kind, it.fingerprint));
    }
    let expired = sqlx::query(
        "UPDATE search_opportunities SET status = 'expired'
         WHERE website_id = $1 AND status = 'open' AND NOT ((kind || chr(1) || fingerprint) = ANY($2))",
    )
    .bind(website_id)
    .bind(&seen)
    .execute(conn)
    .await?
    .rows_affected();
    Ok((created, expired))
}

#[derive(Debug, Default)]
pub struct OpportunityFilter {
    pub status: Option<String>,
    pub kind: Option<String>,
}

/// Keyset-paginated in detection order. For a ranked list use
/// [`top_search_opportunities`].
pub async fn list_search_opportunities(
    tx: &mut TenantTx,
    website_id: Uuid,
    f: &OpportunityFilter,
    page: &PageRequest,
) -> DbResult<Vec<SearchOpportunity>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {OPP_COLS} FROM search_opportunities
         WHERE website_id = $1 AND ($2::text IS NULL OR status = $2) AND ($3::text IS NULL OR kind = $3)
           AND id > $4
         ORDER BY id LIMIT $5"
    ))
    .bind(website_id)
    .bind(&f.status)
    .bind(&f.kind)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn top_search_opportunities(
    conn: &mut PgConnection,
    website_id: Uuid,
    limit: i64,
) -> DbResult<Vec<SearchOpportunity>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {OPP_COLS} FROM search_opportunities WHERE website_id = $1 AND status = 'open'
         ORDER BY score DESC, id LIMIT $2"
    ))
    .bind(website_id)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

pub async fn get_search_opportunity(tx: &mut TenantTx, id: Uuid) -> DbResult<SearchOpportunity> {
    Ok(sqlx::query_as(&format!(
        "SELECT {OPP_COLS} FROM search_opportunities WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn set_search_opportunity_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
) -> DbResult<SearchOpportunity> {
    Ok(sqlx::query_as(&format!(
        "UPDATE search_opportunities SET status = $2 WHERE id = $1 RETURNING {OPP_COLS}"
    ))
    .bind(id)
    .bind(status)
    .fetch_one(tx.conn())
    .await?)
}
