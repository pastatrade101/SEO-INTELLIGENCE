# Implementation progress

Last updated: 2026-12-11. Status values: **Done** (implemented with passing automated tests), **Partial**, **Not started**, **Pending live verification** (needs credentials or systems not available in this environment).

## Phase summary

| Phase | Status |
|---|---|
| 0 Discovery and architecture | **Done**: `phase-0-discovery.md`, ADRs 0001–0005, `threat-model.md`, `database-design.md`, `agent-protocol.md`, `roadmap.md`, `risk-register.md`, `testing-strategy.md`, `openapi.json` |
| 1 Core foundation | **Done** |
| 2 Crawler, technical SEO and monitoring | **Done**, with live verification pending (see below) |
| 3 Search intelligence | **Partial**: Search Console connection, sync, performance and opportunities are done (live verification pending); GA4, content intelligence, competitor monitoring and the prioritization engine are not started |
| 4–7 | **Not started** |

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
| OpenAPI specification | Done | `api_flow::openapi_document_lists_every_route`; `docs/openapi.json` (70 paths as of Phase 3) |
| Docker deployment | Done | Image built (distroless `cc-debian12:nonroot`, 69 MB), and the full compose stack (postgres, migrate, api, worker, scheduler) was started and checked. Caddy/TLS was not exercised, because it needs a public hostname. |

## Phase 2 checklist

| Item | Status | Evidence |
|---|---|---|
| SSRF-safe fetcher (IP checks on every resolution, pinned connections, redirect re-checks, port allowlist, decompressed-size caps) | Done | `crates/fetch/tests/fetch.rs`, unit tests in `crates/fetch/src/ip.rs`; ADR 0006 |
| robots.txt (RFC 9309), sitemaps (index, gzip, text), URL normalization, crawl-trap heuristics | Done | `crates/crawler` unit tests (15) |
| Crawl runner: budgets, per-host politeness, pause / resume / cancel, emergency stop, conditional GET, change detection | Done | `crawl::crawl_finds_issues_verifies_fixes_and_detects_regressions`, `crawl::crawl_can_be_paused_resumed_and_cancelled` |
| Crash recovery of a crawl | Partial | URLs left `fetching` are re-queued when the job is reclaimed (`crawls::mark_running`); job reclaim is covered by the engine tests, but there is no dedicated crawl-crash test yet |
| Page snapshots and history | Done | per-page report and snapshot endpoints; 304 reuse asserted (`pages_not_modified ≥ 1`) |
| Technical SEO rules (57) with evidence, recommendation, effort, impact, classification | Done | `crates/audit/tests/audit.rs`; `docs/audit-rules.md` |
| Internal link graph (PageRank, click depth, orphans) and link suggestions | Done | audit tests; `/link-opportunities` |
| Findings lifecycle (resolution verified by crawl, regressions reopen, people can ignore but not resolve) | Done | `crawl::crawl_finds_issues_verifies_fixes_and_detects_regressions` |
| Site-owner outputs: ranked action plan, website report with an explicit basis, per-page report | Done | same test |
| Uptime / SSL / DNS / robots / sitemap monitors | Done | `crates/monitoring/tests/checks.rs` (rcgen certificates, static DNS) and `monitoring::downtime_raises_one_incident_notifies_signed_and_recovers` |
| Incidents (dedup, escalation, acknowledge, resolve, reminders) and maintenance windows | Done | same monitoring test |
| Notifications: signed webhooks | Done | same monitoring test verifies the HMAC |
| Notifications: e-mail (SMTP) | Pending live verification | Implemented with lettre; no SMTP server here. Without `SEO_SMTP_URL` e-mail channels are refused with an explanation |
| JavaScript rendering | Not started | Websites asking for it get a 422 that says so (`crawl::javascript_rendering_is_refused_honestly`) |
| WhatsApp / push notifications | Not started | |
| Full website report (JSON for the dashboard; HTML and Markdown exports) with headline, basis and limitations, quick wins, ranked plan, changes, issues by area, worst pages, coverage and response times, internal linking, monitoring and trend | Done | `crawl::crawl_finds_issues_verifies_fixes_and_detects_regressions` (all three formats; hostile page content stays escaped; CSP and download headers), `seo-report` unit tests; guide in `docs/reports.md` |
| Tenant isolation of all new tables | Done | RLS on every Phase 2 table; cross-organization 404s asserted in the crawl and monitoring tests |

### Phase 2 verification log (2026-12-11)
- `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`: clean.
- `cargo test --workspace` against PostgreSQL 16: **94 passed**, 0 failed.
- `cargo audit` (first run): upgraded hickory-resolver 0.25→0.26 and quick-xml 0.38→0.42, clearing 19 advisories. Remaining: `rsa` (RUSTSEC-2023-0071) and `libsqlite3-sys` (RUSTSEC-2026-0459) are lockfile entries from sqlx's MySQL/SQLite backends, which are not enabled; `cargo tree -i` shows nothing builds them. Unmaintained warnings: `chrono`, `fxhash` (via scraper), `paste`.
- The end-to-end tests run the real worker against a local fixture website. Its hostname resolves only through a static resolver to 127.0.0.1, which is allow-listed for tests. Fixture content is labelled as such. No real website was contacted.
- Bugs found by the tests and fixed: (1) monitor check jobs were deduplicated per second, so two dispatches in the same second ran one check (the key now uses microseconds); (2) SimHash mixing was too weak to catch near-duplicates (splitmix64 finalizer added); (3) sitemap URLs lost `&amp;` entities with quick-xml ≥0.38.
- **Live verification pending:** crawling real websites, public DNS, real certificates and SMTP. This sandbox's network policy blocks arbitrary hosts, and the crawler deliberately ignores HTTP proxies (ADR 0006), so a real-site crawl has to run on a host with direct outbound access.

## Phase 3 checklist (search intelligence)

| Item | Status | Evidence |
|---|---|---|
| Google OAuth (PKCE, read-only scope, single-use hashed state, encrypted refresh token, re-authorization detection) | Done; pending live verification | `search_console::search_console_connect_sync_report_and_lifecycle`; `crates/google/tests/client.rs`; ADR 0007 |
| Search Console sync: totals, pages, queries, countries, devices, search appearance, sitemaps; incremental, final data only, windowed, idempotent; quotas and retries; sync history; daily schedule | Done; pending live verification | same test (asserts no request past the final-data cutoff, re-sync gives the same totals, 429 retry, scheduled sync) |
| Performance API with period comparison and data notes | Done | same test (totals equal the fixture sums) |
| Search opportunities (low CTR for position, near first page, declining pages, emerging queries, cannibalization, slipping rankings, mobile CTR gap) | Done | `seo_google::insights` unit tests, plus the same API test |
| Search section in the website report (JSON, HTML, Markdown) | Done | same test |
| URL Inspection API | Not started | |
| Seasonal analysis (needs 13+ months), country gaps, unintended queries | Not started | |
| GA4 Data API | Not started | |
| Content intelligence, competitor monitoring, prioritization engine | Not started | |

### Phase 3 verification log (2026-12-11)
- `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`: clean.
- `cargo test --workspace` against PostgreSQL 16: **117 passed**, 0 failed.
- Google was not contacted. The tests use `seo_google::mock`, a local stand-in for the OAuth token endpoint and the Search Console API. It is enabled only through the `mock` feature in dev-dependencies, and its data is labelled TEST FIXTURE.
- Bug found by the tests and fixed: a manual sync requested in the same minute as the previous one returned the already finished job instead of starting a new one. Manual syncs are no longer deduplicated by key; overlap is prevented by the running-sync check.

### First real-site run (2026-12-11/12, macOS, local PostgreSQL 16 in Docker)
The first crawl of a live website (a ~320-URL tourism site with image sitemaps and a German section) found four defects. All are fixed and covered by `crawl::image_sitemaps_canonical_indexability_timing_and_vanished_urls` plus unit tests:
1. **Image sitemaps produced fake URLs.** The sitemap parser matched elements by local name, so `<image:loc>` was appended to the page's `<loc>` (`/blog/xhttps://cdn…/lg.webp`). 172 fake 404s and 172 "sitemap lists non-indexable URL" findings resulted. Only direct children of `<url>`/`<sitemap>` are read now (`sitemap::tests::image_extension_loc_is_not_the_page_url`).
2. **Findings on vanished URLs stayed open forever.** Only pages fetched again could resolve. A complete crawl now also resolves findings on pages it did not reach at all, with the event note "URL no longer found". Verified live: the 344 fake findings above closed on the next crawl.
3. **Response times were empty on repeat crawls.** Timing was read from snapshots, which are written only when a page changes; an unchanged re-crawl gave 0 samples. `crawl_pages.response_ms` (migration `20261214000001`) now records every fresh fetch. Live: 0 → 269 samples.
4. **The crawler's "indexable" ignored canonicals.** `crawl_pages.indexable` counted pages canonicalised to another URL as indexable, unlike the audit rules, and the 304 path ignored `X-Robots-Tag`. Both now use one definition (unit test `run::tests::x_robots_tag_noindex_forms`).
- Also: `crates/db/build.rs` makes cargo rebuild when a migration is added (`sqlx::migrate!` embeds them at compile time).
- `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`: clean. `cargo test --workspace`: **120 passed**, 0 failed.
- Live Google Search Console verification is still pending: an OAuth client exists for local testing, but no account has been connected yet.

### SEO Check web app: React dashboard (2026-12-12, branch `claude/seo-check-react-ui`)
- The Blade pages in `web/` were replaced by Inertia.js + React 19 pages with shadcn/ui-style components on Tailwind CSS 4, Apache ECharts for charts and AG Grid Community for sortable, filterable tables. Routes, `SeoEngine` and the engine calls are unchanged.
- The results page follows the "Lab Results" look: a Results panel of measurements beside SEO Check's healthy ranges with H flags (`ReportView::panel()`), an interpretation card, the ranked fix list with details, a trend chart, the method and limitations, and tabs for issues, changes, pages, crawl, links, search, alerts and a glossary.
- Quote requests: every results page leads to a short form (issues ticked, each with its benefit; name, e-mail, optional phone). Requests are stored in `quote_requests` and e-mailed through Resend's API (no new package), with an optional WhatsApp link. `QuoteRequestTest` covers sending, missing settings, Resend errors, escaping and the honeypot.
- `php artisan test` (PHP 8.4): **22 passed** (16 before the quote form), including new feature tests for the results, progress and engine-down pages against a faked engine and a sample report (`web/tests/Fixtures/report.json`). Pages were also server-rendered with sample data to catch runtime errors. Not yet checked in a real browser against a live engine.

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
| 2 | Concurrent crawling within limits | **Done**: per-host concurrency and delay, global limit, page and depth budgets; live internet crawl pending |
| 3 | Technical SEO findings with evidence | **Done**: 57 rules, evidence stored per finding |
| 4 | Historical page snapshots | **Done** |
| 5 | Internal linking opportunities | **Done** (suggestions only; nothing is written to sites) |
| 6 | Search Console sync | **Done** against a local mock of Google (OAuth with PKCE, incremental final-data sync, quotas and retries, re-authorization handling); **live verification pending** (needs a Google OAuth client and a verified property) |
| 7 | Search opportunities | **Done**: 7 deterministic kinds using the site's own baselines, with lifecycle (`search_console` test, `seo_google::insights` unit tests); seasonal and country gaps not yet |
| 8 | Connect an existing SEO agent | **Partial**: enrollment, authentication, heartbeat and capabilities are done. The TypeScript SDK and pilot adapter (Phase 4) are blocked on access to an existing agent's code (risk R1). |
| 9 | Dispatch authorized jobs securely | **Partial**: durable internal jobs are done; agent job dispatch is Phase 4 |
| 10–15 | Proposals, approvals, execution, validation, rollback, measurement | Not started (Phase 5). Monitor-only default, autopilot refusal and emergency-stop flags are in place. |
| 16 | Incident notifications | **Done** for webhooks; e-mail pending live SMTP verification |
| 17 | Operate without external AI | **Done so far**: nothing in Phase 1 uses AI |
| 18 | AI budgets | Not started (Phase 6) |
| 19 | Strict tenant isolation | **Done** for every Phase 1 table; new tables must add the RLS policy and a test |
| 20 | Recover from interrupted jobs and worker failures | **Done**: `crashed_worker_job_is_reclaimed_and_stale_worker_cannot_overwrite`, `lease_expiry_on_final_attempt_dead_letters`, `graceful_shutdown_drains_in_flight_work` |

## Production hardening of crawler and reports (2026-12-12)

- Crawler: per-request timeout setting (`request_timeout_ms`, 1 000-60 000; unset keeps the fetcher default), retries for 429, 5xx, timeouts and connection errors (`max_retries` 0-5, default 2) with exponential backoff (`retry_backoff_ms`, default 2 000, honours Retry-After, capped at 30 s), per-host slow-down after 429/503. Every attempt is kept on the crawl page (`observations`: time, status, ms, request id).
- Findings: three new rules (`http.intermittent_error`, `http.rate_limited`, `performance.slow_server_response`), persistence within a crawl (observed once, reproduced, intermittent), richer evidence, `times_seen` across crawls, JS-shell detection with lower confidence.
- Ranking: four priority groups so outages come first; shared root cause (`depends_on`) for broken links and sitemap entries that point at 5xx pages.
- Fix verification: failed fetches, 5xx and 429 answers no longer resolve findings on that page.
- Reports: counts in separate units, first crawl reported as a baseline, crawl activity with "not recorded" instead of 0, settings to change kept apart from website fixes, every kind of issue in an appendix, times in a chosen offset (`tz`).
- PDF: drawn by the engine (`format=pdf`), branded from the web app's config; the web app's print stylesheet no longer leaves room for the browser's own header and footer.
- Tests: `crates/audit/tests/evidence.rs`, `crates/report/tests/pdf_render.rs` (renders seven fixture PDFs; set `PDF_OUT` to keep them), ranking tests in `seo-db`, API PDF test, worker recheck test.

## Crawl reliability and report review (2026-12-12, second round)

- Crawler: up to 16 parallel requests per host with the delay shared between them; a host in a long run of errors gets fewer retries and one step more spacing per 8 errors in a row; overall time limit per crawl (`max_crawl_minutes`); default page timeout 20 s. A fixture site with 12 bare 503 pages now finishes in about 6 s (it took 62 s before the fix).
- Worker: the crawl runs in its own task, so a panic becomes a retryable error; when the last attempt fails the crawl is closed as `failed` / `engine_error`.
- API: all crawl settings are validated and settable through `crawl_config`.
- Reports (from a review of a real PDF): coverage numbers that add up, evidence lines under example URLs, an optional link to the full findings, confidence as words, an explained changes sample, honest wording about slow-down answers that the crawl itself may cause, and a tagged PDF with larger small text.
- Tests: `a_site_full_of_503s_is_crawled_quickly_and_reported_honestly` (API), report unit tests for coverage, evidence and confidence wording, tag-structure assertions in the PDF tests. Workspace: 162 tests passed.

## Known limitations and open items
- **Caddy / automatic HTTPS:** not exercised; it needs a real public hostname and DNS.
- **cargo-audit:** run manually (see Phase 2 log); still to be added to CI (threat T19).
- **Rate limiting** is per API instance (in memory); see the note in `crates/auth/src/ratelimit.rs`.
- **Users** are created by platform admins with an initial password. Invitations, password reset, MFA and SSO are not implemented.
- **Backup restore** is documented but not yet rehearsed.
- **No JavaScript rendering.** Pages are analysed as raw HTML; findings on script-built pages carry lower confidence and a note. A rendering service is not included.
- **PDF fonts and PDF/UA:** the engine's PDF uses the standard Helvetica fonts (Latin-1 text), not embedded. Characters outside that set print as "?". The PDF is tagged, but without embedded fonts it is not fully PDF/UA, and no external checker (veraPDF, PAC) has been run on it.
- **No real-user or Core Web Vitals data.** Response times are what the crawler measured from one place.
- **No benchmarks yet.** None are claimed. Throughput and memory measurements are a Phase 7 deliverable.
- **Existing SEO agents** have not been inspected: none were available in this environment (risk R1).
