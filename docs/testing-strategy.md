# Testing strategy

## Layers
- **Unit tests** (in each crate): pure logic such as crypto, signature canonicalization, backoff, permission mapping, config validation and input validation.
- **Integration tests** (`apps/api/tests`, `crates/job-engine/tests`): run against a real PostgreSQL. Each test binary creates a throwaway database named `seo_test_<uuid>`, runs the migrations as the owner, connects as the non-superuser runtime roles (so RLS is really exercised), and drops the database at the end.
- **API contract tests:** the OpenAPI document is generated and checked for every registered route, and handlers are exercised through `tower::ServiceExt::oneshot` against the real router.
- **Fixtures:** external services (Google, GitHub, Claude) are tested with local fixture servers, clearly labelled as such. Live verification is tracked as pending in `docs/progress.md`.

## Running
```bash
# one-time: start Postgres and create roles (needs a superuser URL)
export TEST_DATABASE_ADMIN_URL=postgres://postgres@localhost/postgres
./scripts/setup-test-db.sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
Integration tests fail, rather than silently skipping, when `TEST_DATABASE_ADMIN_URL` is unset.

## Required coverage by phase
Phase 1: authentication, authorization, tenant isolation, agent enrollment, agent signature and replay rejection, job idempotency, lease expiry recovery, retry → dead-letter, scheduler idempotency, migrations apply cleanly.
Later phases add the categories listed in section 33 of the brief as their features arrive.

No destructive tests are run against production systems. No test contacts a real client website.
