# ADR 0002: Technology stack

Status: Accepted (2026-12-11)

## Decision
| Concern | Choice | Notes |
|---|---|---|
| Language | Rust stable (1.97 at time of writing) | |
| HTTP | Axum 0.8, Tower, tower-http | |
| Async runtime | Tokio | |
| Database | PostgreSQL 16 via SQLx 0.8 (runtime queries, no compile-time macros) | Runtime queries mean builds do not need a live database or an offline query cache. Every query is still parameterised. |
| Migrations | SQLx migrator, plain SQL files in `migrations/` | Run by the `cli migrate` command with the owner role, never by the API at startup. |
| Password hashing | Argon2id (`argon2` crate, default OWASP parameters) | |
| Secret encryption at rest | XChaCha20-Poly1305 with a 256-bit master key from the environment | Used for agent signing secrets now, OAuth tokens later. Key rotation is supported through a key id stored with every ciphertext. |
| Request signing | HMAC-SHA256 | See `docs/agent-protocol.md`. |
| IDs | UUID v7 | Time-ordered, so they work as keyset pagination cursors. |
| OpenAPI | `utoipa` 5, generated from handler annotations, served at `/api/v1/openapi.json` | |
| Logging and metrics | `tracing` with JSON output; Prometheus text endpoint at `/metrics` | OpenTelemetry OTLP export is deferred (ADR 0005). |
| TLS (outbound) | rustls | |
| Reverse proxy | Caddy | |

## Rejected or deferred
- **"Laravel Rust":** I could not independently verify an official, mature, security-reviewed implementation of this framework. Per the brief, it is not used in the production foundation.
- **pgvector:** optional. It is not installed in the development cluster, and no Phase 1 migration depends on it. It is enabled by a later, separate migration only where the extension is available.
- **Redis / NATS / ClickHouse:** not justified by any current workload.
