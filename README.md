# SEO Intelligence & Continuous Optimization Platform

Self-hosted, multi-tenant platform for monitoring and improving the search performance of many websites from one place. It is written in Rust (Axum, Tokio, SQLx) on PostgreSQL.

**Current state: Phase 1 (core foundation) is complete.** Crawling, SEO analysis, Google integrations and optimization workflows are not built yet. See [`docs/progress.md`](docs/progress.md) for exactly what exists and how it was verified, and [`docs/roadmap.md`](docs/roadmap.md) for what comes next.

## What works today
- Organizations → workspaces → clients → projects → websites (domains, environments, targeting, crawl limits). Every website starts in **monitor-only** mode.
- Users, sessions and role-based access (owner / admin / editor / viewer) with escalation protection.
- Tenant isolation enforced in the application **and** by PostgreSQL row-level security.
- Operations Agent Protocol v1 for existing website agents: single-use enrollment, HMAC-signed requests with replay protection, heartbeats, capability declaration, credential rotation and revocation, and emergency-stop propagation.
- Durable PostgreSQL job queue with leases, retries, dead-lettering, idempotency, cancellation and crash recovery, plus an interval scheduler.
- Append-only audit log, JSON logs with secret redaction, Prometheus metrics, health checks and an OpenAPI spec.

## Layout
```
apps/       api, worker, scheduler, cli          (binaries)
crates/     core, config, db, security, auth,    (libraries)
            job-engine, agent-protocol, observability, test-support
migrations/ SQL migrations
web/        Laravel front end "SEO Check": enter a URL, live progress, plain-language results (see web/README.md)
deployment/ Dockerfile, docker-compose, Caddy, Postgres init
docs/       ADRs, threat model, protocol, DB design, deployment, progress
```

## Development
```bash
# PostgreSQL 16 running locally; a superuser URL is needed for tests
export TEST_DATABASE_ADMIN_URL=postgres://postgres:<pw>@localhost/postgres
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Each integration test creates and drops its own database using dedicated `seo_test_*` roles.

Running locally: see [`docs/deployment.md`](docs/deployment.md). Regenerate the API spec with `cargo run -p seo-api -- openapi > docs/openapi.json`.

## Key documents
- [Phase 0 discovery](docs/phase-0-discovery.md) · [ADRs](docs/adr/) · [Threat model](docs/threat-model.md) · [Risk register](docs/risk-register.md)
- [Agent protocol](docs/agent-protocol.md) · [Database design](docs/database-design.md) · [Testing strategy](docs/testing-strategy.md)
