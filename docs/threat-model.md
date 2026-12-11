# Threat model

Method: STRIDE per component. Status column: **Mitigated** (implemented and tested), **Phase N** (mitigation designed and scheduled for that phase), **Open** (accepted or unresolved).

## Assets
Client confidential data (analytics, Search Console data, page content, competitors); OAuth tokens; agent secrets; user credentials; the ability to change live websites (the optimization execution path); AI budget.

## Trust boundaries
1. Internet → Caddy → API
2. Agent (on a client website) → API
3. Worker/crawler → arbitrary public internet (and potentially internal networks, which is the SSRF risk)
4. Platform → third-party APIs (Google, GitHub, Claude, notification providers)
5. Platform → PostgreSQL
6. AI model output → platform decision layer

## Threats

| # | Component | Threat | Mitigation | Status |
|---|---|---|---|---|
| T1 | API | Cross-tenant data access through a missing filter | TenantTx plus PostgreSQL RLS (ADR 0003); isolation tests | Mitigated |
| T2 | API | Credential stuffing or brute force on login | Argon2id; per-IP and per-email rate limit; generic error messages | Mitigated |
| T3 | API | Session theft | Opaque 256-bit tokens, only SHA-256 stored; expiry plus idle timeout; logout revokes | Mitigated |
| T4 | API | CSRF | Phase 1 uses bearer tokens, not cookies, so there is no ambient credential. If the SvelteKit dashboard moves to cookies: SameSite=Strict plus a double-submit token | Mitigated (bearer) |
| T5 | API | Privilege escalation inside an organization | Permission checks on every handler; roles from the DB; `owner` role can only be assigned by an owner | Mitigated |
| T6 | Agent | Stolen agent secret | Scoped to one website; rotation; revocation; encrypted at rest; capability policy limits what it can do | Mitigated |
| T7 | Agent | Replay of a signed request | Timestamp window plus nonce store | Mitigated |
| T8 | Agent | Malicious agent submits poisoned findings or results | Schema validation; findings marked with their source; agent results never authorize changes | Phase 4 |
| T9 | Crawler | SSRF to internal services or cloud metadata | Own resolver plus a check on every resolved IP, with the connection pinned to the checked IPs (no rebinding); IP-literal and IPv4-embedded IPv6 checks; per-hop redirect re-check; port allowlist; env proxies ignored (ADR 0006) | Mitigated: `crates/fetch/tests/fetch.rs` |
| T10 | Crawler | Decompression bombs, oversized responses, crawl traps | Body cap on decompressed bytes (HTML 5 MB, robots 512 KiB, sitemaps 50 MiB/50k URLs); page and depth budgets; trap heuristics (repeating segments, parameter explosion, calendars); per-host delay plus robots crawl-delay | Mitigated: fetch, sitemap and URL unit tests |
| T11 | Optimizer | Unauthorized live-site change | Monitor-only default; approval state machine; high-risk list always requires approval; emergency stop; no shell/SQL/free-form code | Phase 5 (emergency-stop flags exist in schema from Phase 1) |
| T12 | AI | Prompt injection from page or competitor content | Content passed only as data; the model proposes, Rust authorization decides; tool allowlist; budgets | Phase 6 |
| T13 | Secrets | Secrets in logs | Sensitive headers redacted; `Secret<T>` wrapper; tests assert no token in log output | Mitigated |
| T14 | DB | API connects as a superuser, bypassing RLS | Startup check refuses superuser or BYPASSRLS roles | Mitigated |
| T15 | Audit | Tampering with audit history | Trigger rejects UPDATE/DELETE/TRUNCATE for every role | Mitigated |
| T16 | Integrations | OAuth token leakage | Encrypted at rest with key ids; least-privilege scopes | Phase 3 |
| T17 | GitHub | Push to a protected branch | Only branch plus pull request; never the default branch; fine-grained token | Phase 5 |
| T18 | Availability | Resource exhaustion through the API | Request body limit, timeouts, global concurrency limit, rate limits | Mitigated |
| T19 | Supply chain | Vulnerable dependency | `cargo audit` | Partial: run on 2026-12-11. hickory and quick-xml were upgraded to clear their advisories. Two remain (`rsa`, `libsqlite3-sys`); they are lockfile-only entries from sqlx's unused MySQL/SQLite backends and are not compiled (`cargo tree -i` prints nothing). Still to be added to CI |
| T20 | Webhooks | Webhook URL used for SSRF | Delivered through the guarded fetcher (T9); https required at creation | Mitigated |
| T21 | Webhooks | Forged notifications to a receiver | HMAC-SHA256 over timestamp and body; per-channel secret, encrypted at rest and shown once | Mitigated: `monitoring::downtime_raises_one_incident_notifies_signed_and_recovers` |
| T22 | Monitoring | Using monitors to probe unrelated hosts | Monitor targets must be the website's domain, a subdomain or an attached domain; minimum interval 60 s | Mitigated (same test) |
| T23 | Notifications | Alert fatigue or flooding | Dedup key with one active incident per key; notify only on create, escalate, remind or recover; failure thresholds; maintenance windows | Mitigated (same test) |
| T24 | Crawler | Hostile page content (scripts, huge or malformed HTML) | Content is parsed only, never executed; stored as data; size caps; text is not rendered by the API | Mitigated |
| T25 | Crawler | Crawling against the site owner's wishes | robots.txt (RFC 9309) always honoured, with a 5xx meaning stop; identifiable user agent; per-host politeness | Mitigated: `crawl::crawl_finds_issues_verifies_fixes_and_detects_regressions` (disallowed URL never fetched) |
| T26 | Google OAuth | Stolen or replayed authorization (CSRF on the callback, code interception) | PKCE (S256); random 256-bit `state`, stored only as a hash, single use, 10-minute expiry; the starting user must still be allowed to manage the organization when the browser returns; the code is exchanged by the worker, never echoed | Mitigated: `search_console::search_console_connect_sync_report_and_lifecycle` (replayed and forged states refused) |
| T27 | Google OAuth | Refresh token disclosure | AES-256-GCM with the master key (AAD = connection id); access tokens kept only in memory for one job; tokens are wrapped in `Secret` (redacted in Debug); code and verifier deleted after exchange; API responses never include them | Mitigated (same test checks the stored ciphertext and responses) |
| T28 | Search Console | Over-broad access or linking another company's property | Read-only scope only; a property can be linked only if the connected account can read it (verified user) and it covers the website's domain | Mitigated (same test) |
| T29 | Search Console | Misleading numbers (unfinished data, sampled or anonymized queries, invented estimates) | Only `dataState=final` is requested and stored; periods end at the last final day; notes explain delay and anonymized queries; opportunities use the site's own baselines and say so; scores are labelled by basis | Mitigated (same test asserts no request goes past the final-data cutoff) |
| T30 | Search Console | Quota exhaustion or rate limiting | Per-client request pacing; 429/quota errors retried with backoff; sync once a day plus manual requests guarded against overlap | Mitigated (same test simulates a 429 and the retry) |
