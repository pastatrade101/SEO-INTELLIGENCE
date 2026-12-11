# Database design

PostgreSQL 16. The schema is defined only by the migrations in `migrations/`; this document explains it. ADR 0003 covers isolation and ADR 0004 covers jobs.

## Conventions
- Primary keys are UUID v7, generated in the application. They are time-ordered, so `id > $cursor` gives stable keyset pagination without an extra sort column.
- Every tenant-scoped table has `organization_id NOT NULL` and the RLS policy `tenant_isolation`.
- Parent/child integrity across tenants is enforced by **composite foreign keys**. For example, `websites (project_id, organization_id) → projects (id, organization_id)`. A row can never reference a parent in another organization, even through a bug in privileged code.
- `created_at` / `updated_at` are `timestamptz`. `updated_at` is maintained by the trigger `touch_updated_at()`.
- Free-form settings (`crawl_config`, `notification_preferences`) are `jsonb`, but the API only writes typed, validated shapes. Unknown keys are rejected.
- No personal data beyond what login needs: email, display name, Argon2id hash. Sessions store only a SHA-256 of the token, with no IP or user agent.

## Phase 1 tables

| Table | Scope | Purpose |
|---|---|---|
| `system_settings` | global | Global emergency stop (`emergency_stop`). |
| `organizations` | global | Tenant root. `shared_learning_enabled` (default **off**) and `emergency_stop`. |
| `users`, `user_sessions` | global | Accounts and opaque sessions (hash only). |
| `roles`, `role_permissions`, `memberships` | global | RBAC. System roles owner/admin/editor/viewer with a `rank` used to prevent escalation. |
| `workspaces` → `clients` → `projects` → `websites` | tenant | Hierarchy from section 5 of the brief. `projects.emergency_stop`. |
| `website_domains` | tenant | Primary, alias and redirect hostnames. The primary domain cannot be deleted. |
| `environments` | tenant | production / staging / development base URLs. |
| `agents`, `agent_capabilities` | tenant | Connected agents and their declared capabilities. |
| `agent_enrollment_tokens` | global (looked up by hash) | Single-use, expiring. |
| `agent_credentials` | global (looked up by key id) | Encrypted signing secret plus encryption key id; supports expiry for rotation overlap. |
| `agent_nonces` | global | Replay protection. Pruned by the scheduled maintenance job. |
| `jobs`, `job_attempts` | tenant (`organization_id` NULL = system job) | Durable queue and attempt history. |
| `schedules` | tenant / system | Interval schedules. Three system maintenance schedules are seeded. |
| `audit_logs` | tenant (NULL = platform-level event) | Append-only; a trigger rejects UPDATE, DELETE and TRUNCATE. |

## Indexes worth knowing
- `jobs_ready_idx (priority, run_at) WHERE status = 'queued'` and `jobs_lease_idx (lease_expires_at) WHERE status = 'running'` serve the claim query.
- `jobs_idempotency_uq` is a unique expression index over `(coalesce(organization_id, nil), kind, idempotency_key)`.
- `(organization_id, id)` on the large tenant tables supports per-tenant keyset pagination.

## Planned tables (later phases)
Listed in the brief, section 28, and **not created yet**: `crawl_jobs`, `crawl_runs`, `pages`, `page_snapshots`, `page_links`, `page_entities`, `seo_rules`, `seo_findings` (Phase 2); `search_queries`, `search_metrics`, `analytics_metrics`, `competitors`, `competitor_snapshots`, `performance_metrics`, `integrations` (Phase 3); `optimization_*`, `experiments`, `deployments` (Phase 5); `incidents`, `notifications` (Phase 2); `ai_requests`, `ai_usage`, `ai_budgets` (Phase 6); `reports` (Phase 3).

High-volume history (`page_snapshots`, `search_metrics`, `analytics_metrics`, `performance_metrics`) will be range-partitioned by month from the start, with retention enforced by dropping partitions.

## Migration procedure
1. Migrations are forward-only SQL files and are applied by `seo-cli migrate` connected as `seo_owner`. The runtime roles cannot change the schema.
2. Each migration runs in a transaction. SQLx records applied versions and checksums in `_sqlx_migrations` and refuses to run if an applied file was edited.
3. Every integration test creates a fresh database and applies all migrations, so a broken migration fails CI.
4. Destructive changes (dropping columns or tables) follow expand → migrate data → contract across two releases.
