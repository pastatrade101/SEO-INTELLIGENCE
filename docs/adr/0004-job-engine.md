# ADR 0004: PostgreSQL-backed durable job engine

Status: Accepted (2026-12-11)

## Decision
- One `jobs` table holds queued, running and finished work. `job_attempts` records every attempt.
- **Claiming:** `UPDATE ... WHERE id IN (SELECT ... FOR UPDATE SKIP LOCKED LIMIT n)` selects jobs whose state is `queued` and whose `run_at` has passed, plus `running` jobs whose lease has expired (crash recovery). The claim sets `lease_owner` and `lease_expires_at` and increments `attempts`.
- **Leases and heartbeats:** while a handler runs, the worker extends the lease every `lease/3`. If the worker dies, the lease expires and another worker reclaims the job.
- **Completion is lease-checked:** `complete` and `fail` only update the row if `lease_owner` still matches. A worker whose lease was lost cannot overwrite the new owner's result.
- **Retries:** exponential backoff with jitter (`base * 2^(attempt-1)`, capped). A job that reaches `max_attempts` becomes `dead` (dead-letter) and stays queryable.
- **Idempotency:** an optional `idempotency_key` is unique per `(organization_id, kind)`. Enqueueing the same key twice returns the existing job.
- **Transactional creation:** `enqueue` accepts any `PgExecutor`, so a job can be created in the same transaction as the domain change that requires it.
- **Cancellation:** queued jobs become `cancelled` immediately. Running jobs get `cancel_requested = true`, and the handler observes it on its next heartbeat.
- **Scheduler:** the `schedules` table defines interval-based recurring jobs. Only one scheduler instance acts at a time (`pg_try_advisory_lock`). Each tick enqueues with the idempotency key `schedule:<id>:<due_epoch>`, so a duplicate scheduler cannot double-enqueue.
- **Bounded concurrency and graceful shutdown:** a semaphore limits in-flight handlers per worker. On SIGTERM the worker stops claiming, waits for in-flight jobs up to a grace period, then exits. Unfinished jobs are reclaimed after their lease expires.

## Consequences
Throughput is bounded by PostgreSQL write capacity. This is ample for the expected scale: thousands of websites with scheduled crawls, not millions of jobs per minute. Benchmark numbers will be recorded in `docs/benchmarks.md` once measured. None are claimed yet.
