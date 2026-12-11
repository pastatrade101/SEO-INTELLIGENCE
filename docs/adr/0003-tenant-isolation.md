# ADR 0003: Tenant isolation in two layers (application scoping plus PostgreSQL row-level security)

Status: Accepted (2026-12-11)

## Context
One client's data must never leak to another. A single missing `WHERE organization_id = ...` in application code is the most likely way this would happen.

## Decision
1. **Application layer.** Every tenant-scoped repository function takes a `TenantTx`. In the API, the organization id passed to `TenantTx` comes only from the `OrgAccess` extractor (verified membership) or from a verified agent credential, never directly from a path or body field. `TenantTx` opens a transaction and runs `set_config('app.org_id', <uuid>, true)`, which is scoped to that transaction.
2. **Database layer.** Every tenant-scoped table has an `organization_id` column and a row-level security policy:
   `organization_id = nullif(current_setting('app.org_id', true), '')::uuid`.
   If the setting is missing, no rows are visible (fail closed).
3. **Database roles** (created by `deployment/postgres/roles.sql`; test runs create separate `seo_test_*` roles):
   - `seo_owner`: owns the schema and runs migrations. Not used at runtime.
   - `seo_app`: used by the API. Subject to RLS.
   - `seo_worker`: used by the worker and scheduler. Has `BYPASSRLS` because it processes jobs for every tenant. Job handlers still open a `TenantTx` for the job's organization before touching tenant data, so isolation is enforced in code for them as well.
4. **Global tables without RLS** (`organizations`, `users`, `user_sessions`, `agent_credentials`, `agent_enrollment_tokens`, `agent_nonces`, `memberships`, `roles`, `role_permissions`, `system_settings`) are needed before an organization is known, for example during login or credential lookup. They are only touched by specific functions in `crates/db` (`users.rs`, `orgs.rs`, `agents.rs`), and those functions look rows up by a secret hash, by user id, or through a verified membership.
5. `audit_logs` is append-only for every role: a trigger rejects `UPDATE`, `DELETE` and `TRUNCATE`.

## Consequences
- Tests run as `seo_app` and prove that a query in organization A cannot see organization B's rows even when the application forgets its filter (`apps/api/tests/tenant_isolation.rs`).
- A PostgreSQL superuser bypasses RLS. Production must never connect the API as a superuser. The API refuses to start if its database role is a superuser or has `BYPASSRLS`.
