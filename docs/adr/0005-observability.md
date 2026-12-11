# ADR 0005: Observability

Status: Accepted (2026-12-11)

## Decision
- Structured JSON logs through `tracing`, with a request id (`x-request-id`) propagated on every HTTP request.
- `Authorization`, `Cookie`, `X-Agent-Signature` and `Set-Cookie` are marked sensitive in tower-http, so they are never logged. Secrets are wrapped in a `Secret<T>` type whose `Debug` implementation prints `[redacted]`.
- Prometheus metrics at `/metrics` on the API: HTTP request counts and latency. Worker job metrics (claimed, succeeded, failed, dead) are emitted as structured log events in Phase 1.
- `/health/live` returns 200 when the process is up. `/health/ready` checks database connectivity and returns 503 if the check fails.
- **Deferred:** OpenTelemetry OTLP trace export. The `tracing` instrumentation is already in place, so adding an OTLP layer later only changes configuration. It is deferred to avoid pinning a fast-moving dependency set before there is a collector to export to.
