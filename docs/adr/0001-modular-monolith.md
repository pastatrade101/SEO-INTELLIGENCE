# ADR 0001: Modular monolith with separately scalable worker processes

Status: Accepted (2026-12-11)

## Context
The brief calls for many logical modules (crawler, technical SEO, link intelligence, search intelligence and others) and for low hosting cost. It also calls for one small team to operate hundreds of websites. A microservice per module would multiply deployment, networking and observability cost without a demonstrated need.

## Decision
- One Cargo workspace. Domain logic lives in library crates under `crates/`. Executables live under `apps/`.
- Binaries: `api` (HTTP + agent protocol), `worker` (durable job execution), `scheduler` (periodic job enqueueing, leader-elected), `cli` (bootstrap and operations).
- All binaries share one PostgreSQL database. Workers scale horizontally by running more `worker` processes. The job queue uses `FOR UPDATE SKIP LOCKED`, so no extra broker is needed.
- A crate is created only when the phase that needs it begins. Phase 1 creates: `core`, `config`, `db`, `security`, `auth` (authentication, authorization and tenancy), `job-engine`, `agent-protocol`, `observability`. The other module names in the brief (`crawler`, `technical-seo` and so on) are added in their phases and are not stubbed with empty code now.

## Consequences
- One deploy unit and one schema; consistent transactions across modules.
- A crate boundary can later become a service boundary if load proves it necessary.
- Redis, NATS and ClickHouse are not introduced. They are revisited only when a measured workload exceeds PostgreSQL (see the risk register).
