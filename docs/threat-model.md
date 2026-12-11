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
| T9 | Crawler | SSRF to internal services or cloud metadata | Resolve DNS then connect to the pinned IP; deny private, loopback, link-local, CGNAT and metadata ranges; re-check on every redirect | Phase 2 |
| T10 | Crawler | Decompression bombs, oversized responses, crawl traps | Body size cap on decompressed bytes; URL count and depth budgets; per-host rate limit | Phase 2 |
| T11 | Optimizer | Unauthorized live-site change | Monitor-only default; approval state machine; high-risk list always requires approval; emergency stop; no shell/SQL/free-form code | Phase 5 (emergency-stop flags exist in schema from Phase 1) |
| T12 | AI | Prompt injection from page or competitor content | Content passed only as data; the model proposes, Rust authorization decides; tool allowlist; budgets | Phase 6 |
| T13 | Secrets | Secrets in logs | Sensitive headers redacted; `Secret<T>` wrapper; tests assert no token in log output | Mitigated |
| T14 | DB | API connects as a superuser, bypassing RLS | Startup check refuses superuser or BYPASSRLS roles | Mitigated |
| T15 | Audit | Tampering with audit history | Trigger rejects UPDATE/DELETE/TRUNCATE for every role | Mitigated |
| T16 | Integrations | OAuth token leakage | Encrypted at rest with key ids; least-privilege scopes | Phase 3 |
| T17 | GitHub | Push to a protected branch | Only branch plus pull request; never the default branch; fine-grained token | Phase 5 |
| T18 | Availability | Resource exhaustion through the API | Request body limit, timeouts, global concurrency limit, rate limits | Mitigated |
| T19 | Supply chain | Vulnerable dependency | `cargo audit` in CI | Open: `cargo-audit` is not installed in this container; to be added to CI |
