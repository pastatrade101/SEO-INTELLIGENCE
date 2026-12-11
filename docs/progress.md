# Implementation progress

Last updated: 2026-12-11. Status values: **Done** (implemented with passing automated tests), **Partial**, **Not started**, **Pending live verification** (needs credentials or systems not available in this environment).

## Phase summary

| Phase | Status |
|---|---|
| 0 Discovery and architecture | **Done**: `phase-0-discovery.md`, ADRs 0001–0005, `threat-model.md`, `database-design.md`, `agent-protocol.md`, `roadmap.md`, `risk-register.md`, `testing-strategy.md`, `openapi.json` |
| 1 Core foundation | **Done** |
| 2–7 | **Not started** |

## Phase 1 checklist

| Item | Status | Evidence |
|---|---|---|
| Rust workspace (modular monolith) | Done | `Cargo.toml`; 4 binaries, 9 library crates |
| Configuration with validation | Done | `crates/config` and its unit tests |
| PostgreSQL migrations | Done | `migrations/`; applied fresh by every integration test |
| Authentication (Argon2id, opaque sessions, idle timeout, logout) | Done | `api_flow::login_logout_and_session_checks`, `login_is_rate_limited` |
| RBAC with escalation protection | Done | `tenant_isolation::role_permissions_are_enforced` |
| Tenant isolation (application + RLS + composite FKs) | Done | `tenant_isolation::row_level_security_holds_even_without_query_filters`, `api_never_crosses_organizations` |
| Organizations / workspaces / clients / projects / websites / domains / environments | Done | `api_flow::register_multiple_independent_websites`, `website_validation` |
| Agent enrollment, signed requests, replay protection, heartbeat, capabilities, rotation, revocation | Done | `tests/agent_protocol.rs` (7 tests) |
| Durable job engine (leases, heartbeats, retries, dead-letter, idempotency, cancellation, crash recovery) | Done | `crates/job-engine/tests/engine.rs` (10 tests) |
| Scheduler (leader lock, idempotent ticks, no catch-up burst) | Done | `engine::scheduler_enqueues_once_per_tick_and_skips_missed_intervals`, `jobs::scheduled_maintenance_runs_end_to_end` |
| Observability (JSON logs, request ids, secret redaction, Prometheus) | Done (OTLP export deferred, ADR 0005) | `log_redaction::secrets_never_appear_in_logs`; manual run below |
| Health / readiness endpoints | Done | `api_flow::health_endpoints` |
| Audit log (append-only) | Done | `tenant_isolation::audit_log_is_append_only` |
| OpenAPI specification | Done | `api_flow::openapi_document_lists_every_route`; `docs/openapi.json` (31 paths) |
| Docker deployment | Done | Image built (distroless `cc-debian12:nonroot`, 69 MB), and the full compose stack (postgres, migrate, api, worker, scheduler) was started and checked. Caddy/TLS was not exercised, because it needs a public hostname. |

## Verification log (2026-12-11, development container: 4 vCPU, 15 GiB RAM)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace` with `TEST_DATABASE_ADMIN_URL` set to PostgreSQL 16.15: **56 tests passed**, 0 failed (23 unit, 33 integration). Integration tests were run repeatedly to check for flakiness. One test (log redaction) was flaky because of shared tracing state and was moved to its own binary.
- Manual end-to-end run of the real binaries: `scripts/setup-db.sh` → `seo-cli migrate` → `seo-cli bootstrap` (a second bootstrap is refused) → API refuses to start with the `BYPASSRLS` role → API, worker and scheduler started → login, workspace, project and website created over HTTP (website defaulted to `monitor`) → the scheduler enqueued the 3 maintenance jobs and the worker completed them → `/metrics` labelled by route → SIGTERM: all three processes stopped cleanly, the worker reported "drained cleanly" → no tokens or passwords found in any log.
- Container build and compose smoke test: `docker build -f deployment/docker/Dockerfile` succeeded. The sandbox needed its proxy CA and proxy variables passed into the build, through a variant Dockerfile that is not committed, because the committed one needs no proxy. With throwaway secrets, `docker compose up` brought up postgres (roles created by `init.sh`), `migrate` (exit 0), api, worker and scheduler. The scheduler took leadership and enqueued 3 jobs, all 3 succeeded, and `/health/ready` returned 200 `{"database":"ok"}` from inside the compose network. The stack and its volume were then removed.
- Bugs found by the tests and fixed: (1) `notification_preferences` defaulted `min_severity` to an empty string when the object was omitted, which rejected valid requests; (2) a tracing span guard was held across `.await` in the worker.

## Acceptance criteria (brief, section 34)

| # | Criterion | Status |
|---|---|---|
| 1 | Register multiple independent websites | **Done**: `register_multiple_independent_websites` |
| 2 | Concurrent crawling within limits | Not started (Phase 2). Crawl limits are already validated and stored per website. |
| 3 | Technical SEO findings with evidence | Not started (Phase 2) |
| 4 | Historical page snapshots | Not started (Phase 2) |
| 5 | Internal linking opportunities | Not started (Phase 2) |
| 6 | Search Console sync | Not started (Phase 3); live verification will need OAuth credentials |
| 7 | Search opportunities | Not started (Phase 3) |
| 8 | Connect an existing SEO agent | **Partial**: enrollment, authentication, heartbeat and capabilities are done. The TypeScript SDK and pilot adapter (Phase 4) are blocked on access to an existing agent's code (risk R1). |
| 9 | Dispatch authorized jobs securely | **Partial**: durable internal jobs are done; agent job dispatch is Phase 4 |
| 10–15 | Proposals, approvals, execution, validation, rollback, measurement | Not started (Phase 5). Monitor-only default, autopilot refusal and emergency-stop flags are in place. |
| 16 | Incident notifications | Not started (Phase 2) |
| 17 | Operate without external AI | **Done so far**: nothing in Phase 1 uses AI |
| 18 | AI budgets | Not started (Phase 6) |
| 19 | Strict tenant isolation | **Done** for every Phase 1 table; new tables must add the RLS policy and a test |
| 20 | Recover from interrupted jobs and worker failures | **Done**: `crashed_worker_job_is_reclaimed_and_stale_worker_cannot_overwrite`, `lease_expiry_on_final_attempt_dead_letters`, `graceful_shutdown_drains_in_flight_work` |

## Known limitations and open items
- **Caddy / automatic HTTPS:** not exercised; it needs a real public hostname and DNS.
- **cargo-audit:** not installed here. Add `cargo audit` to CI (threat T19).
- **Rate limiting** is per API instance (in memory); see the note in `crates/auth/src/ratelimit.rs`.
- **Users** are created by platform admins with an initial password. Invitations, password reset, MFA and SSO are not implemented.
- **Backup restore** is documented but not yet rehearsed.
- **No benchmarks yet.** None are claimed. Throughput and memory measurements are a Phase 7 deliverable.
- **Existing SEO agents** have not been inspected: none were available in this environment (risk R1).
