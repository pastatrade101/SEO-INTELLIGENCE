//! Integration-test harness: a throwaway database per test, migrated by an
//! owner role and accessed through non-superuser runtime roles, so row-level
//! security is genuinely exercised.
//!
//! Requires `TEST_DATABASE_ADMIN_URL` (a superuser URL on a development
//! cluster). Tests fail loudly without it rather than silently skipping.
//! The harness uses dedicated `seo_test_*` roles and never touches the
//! production role names.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, Executor, PgPool};
use uuid::Uuid;

pub const OWNER: &str = "seo_test_owner";
pub const APP: &str = "seo_test_app";
pub const WORKER: &str = "seo_test_worker";
const PASSWORD: &str = "seo_test_only_password";

pub struct TestDb {
    pub name: String,
    admin: PgConnectOptions,
    /// Runtime role subject to RLS (what the API uses).
    pub app: PgPool,
    /// Runtime role with BYPASSRLS (what the worker and scheduler use).
    pub worker: PgPool,
    /// Schema owner, for test setup only.
    pub owner: PgPool,
}

fn admin_options() -> PgConnectOptions {
    let url = std::env::var("TEST_DATABASE_ADMIN_URL").expect(
        "TEST_DATABASE_ADMIN_URL must be set to a superuser URL on a development PostgreSQL \
         cluster (see docs/testing-strategy.md)",
    );
    url.parse::<PgConnectOptions>()
        .expect("TEST_DATABASE_ADMIN_URL is not a valid postgres URL")
        .disable_statement_logging()
}

async fn ensure_roles(admin: &PgPool) {
    // Serialise role creation across concurrently starting tests.
    let mut tx = admin.begin().await.expect("begin");
    tx.execute("SELECT pg_advisory_xact_lock(727274)")
        .await
        .expect("lock");
    for (role, attrs) in [
        (OWNER, "LOGIN NOSUPERUSER NOBYPASSRLS"),
        (APP, "LOGIN NOSUPERUSER NOBYPASSRLS"),
        (WORKER, "LOGIN NOSUPERUSER BYPASSRLS"),
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)")
                .bind(role)
                .fetch_one(&mut *tx)
                .await
                .expect("role check");
        if !exists {
            tx.execute(format!("CREATE ROLE {role} {attrs} PASSWORD '{PASSWORD}'").as_str())
                .await
                .expect("create role");
        }
    }
    tx.commit().await.expect("commit");
}

impl TestDb {
    pub async fn new() -> Self {
        let admin_opts = admin_options();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(admin_opts.clone())
            .await
            .expect("connect admin");
        ensure_roles(&admin).await;
        let name = format!("seo_test_{}", Uuid::new_v4().simple());
        admin
            .execute(format!("CREATE DATABASE {name} OWNER {OWNER}").as_str())
            .await
            .expect("create database");
        admin.close().await;

        // Same grants as deployment/postgres/database-grants.sql, for the test roles.
        let db_admin = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin_opts.clone().database(&name))
            .await
            .expect("connect test db as admin");
        for stmt in [
            "REVOKE ALL ON SCHEMA public FROM PUBLIC".to_string(),
            format!("GRANT USAGE, CREATE ON SCHEMA public TO {OWNER}"),
            format!("GRANT USAGE ON SCHEMA public TO {APP}, {WORKER}"),
            format!("ALTER DEFAULT PRIVILEGES FOR ROLE {OWNER} IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {APP}, {WORKER}"),
            format!("ALTER DEFAULT PRIVILEGES FOR ROLE {OWNER} IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO {APP}, {WORKER}"),
            format!("ALTER DEFAULT PRIVILEGES FOR ROLE {OWNER} IN SCHEMA public GRANT EXECUTE ON FUNCTIONS TO {APP}, {WORKER}"),
        ] {
            db_admin.execute(stmt.as_str()).await.expect("grant");
        }
        db_admin.close().await;

        let as_role = |role: &str| {
            admin_opts
                .clone()
                .database(&name)
                .username(role)
                .password(PASSWORD)
        };
        let owner = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(as_role(OWNER))
            .await
            .expect("connect owner");
        seo_db::migrate(&owner).await.expect("migrations apply");
        let app = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(as_role(APP))
            .await
            .expect("connect app");
        let worker = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(as_role(WORKER))
            .await
            .expect("connect worker");
        Self {
            name,
            admin: admin_opts,
            app,
            worker,
            owner,
        }
    }
}

impl Drop for TestDb {
    /// Drop the database even when the test panicked. Runs on a separate
    /// thread with its own runtime because Drop cannot be async.
    fn drop(&mut self) {
        let name = self.name.clone();
        let admin = self.admin.clone();
        // WITH (FORCE) terminates this test's remaining connections.
        let _ = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            rt.block_on(async move {
                if let Ok(pool) = PgPoolOptions::new()
                    .max_connections(1)
                    .connect_with(admin)
                    .await
                {
                    let _ = pool
                        .execute(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)").as_str())
                        .await;
                }
            });
        })
        .join();
    }
}
