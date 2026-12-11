//! PostgreSQL access: pool setup, migrations, tenant-scoped transactions and
//! repositories. Every query is parameterised; there is no string-built SQL
//! with user input anywhere in this crate.

pub mod agents;
pub mod audit;
pub mod crawls;
pub mod findings;
pub mod hierarchy;
pub mod incidents;
pub mod monitoring;
pub mod orgs;
pub mod reports;
pub mod search;
pub mod users;

use std::time::Duration;

use seo_config::DatabaseConfig;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

pub use sqlx;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid reference: {0}")]
    InvalidReference(String),
    #[error("constraint violated: {0}")]
    Constraint(String),
    #[error(transparent)]
    Sqlx(sqlx::Error),
}

impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::RowNotFound => DbError::NotFound,
            sqlx::Error::Database(db) => {
                let constraint = db.constraint().unwrap_or("").to_string();
                match db.code().as_deref() {
                    Some("23505") => DbError::Conflict(constraint),
                    Some("23503") => DbError::InvalidReference(constraint),
                    Some("23514") | Some("23502") | Some("22P02") => {
                        DbError::Constraint(constraint)
                    }
                    _ => DbError::Sqlx(e),
                }
            }
            _ => DbError::Sqlx(e),
        }
    }
}

pub type DbResult<T> = Result<T, DbError>;

pub async fn connect(cfg: &DatabaseConfig) -> DbResult<PgPool> {
    let opts: PgConnectOptions = cfg.url.expose().parse()?;
    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .acquire_timeout(cfg.acquire_timeout)
        .idle_timeout(Some(Duration::from_secs(600)))
        .connect_with(opts.application_name("seo-intelligence"))
        .await?;
    Ok(pool)
}

/// Run pending migrations. Must be called with the schema owner's pool.
pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    MIGRATOR.run(pool).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRole {
    /// API: must be subject to row-level security.
    Api,
    /// Worker/scheduler: needs BYPASSRLS to process every tenant's jobs.
    Worker,
}

/// Refuse to run with a database role that would silently weaken isolation
/// (ADR 0003, threat T14).
pub async fn check_runtime_role(pool: &PgPool, expected: RuntimeRole) -> Result<(), String> {
    let (name, superuser, bypass): (String, bool, bool) = sqlx::query_as(
        "SELECT rolname, rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_one(pool)
    .await
    .map_err(|e| format!("could not inspect database role: {e}"))?;
    if superuser {
        return Err(format!(
            "database role {name} is a superuser; connect with a dedicated runtime role"
        ));
    }
    match expected {
        RuntimeRole::Api if bypass => Err(format!(
            "database role {name} has BYPASSRLS; the API must use a role subject to row-level security"
        )),
        RuntimeRole::Worker if !bypass => Err(format!(
            "database role {name} lacks BYPASSRLS; the worker role needs it to process all tenants' jobs"
        )),
        _ => Ok(()),
    }
}

pub async fn ping(pool: &PgPool) -> bool {
    sqlx::query("SELECT 1").execute(pool).await.is_ok()
}

/// A transaction bound to one organization. Row-level security policies only
/// expose that organization's rows inside it (ADR 0003).
pub struct TenantTx {
    tx: Transaction<'static, Postgres>,
    org_id: Uuid,
}

impl TenantTx {
    pub async fn begin(pool: &PgPool, org_id: Uuid) -> DbResult<Self> {
        let tx = pool.begin().await?;
        Self::from_tx(tx, org_id).await
    }

    /// Bind an already-open transaction to an organization (used when the
    /// organization is only known after a global lookup in the same transaction).
    pub async fn from_tx(mut tx: Transaction<'static, Postgres>, org_id: Uuid) -> DbResult<Self> {
        sqlx::query("SELECT set_config('app.org_id', $1, true)")
            .bind(org_id.to_string())
            .execute(&mut *tx)
            .await?;
        Ok(Self { tx, org_id })
    }

    pub fn org_id(&self) -> Uuid {
        self.org_id
    }

    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    pub async fn commit(self) -> DbResult<()> {
        self.tx.commit().await?;
        Ok(())
    }
}
