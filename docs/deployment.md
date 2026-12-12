# Deployment, backup and recovery (Phase 1)

## Single host with Docker Compose
```bash
cp deployment/env.example deployment/.env      # fill in every value
docker build -f deployment/docker/Dockerfile -t seo-intelligence:local .
docker run --rm seo-intelligence:local seo-cli generate-master-key   # put into SEO_MASTER_KEY
docker compose -f deployment/docker-compose.yml --env-file deployment/.env up -d
```
Startup order: `postgres` (init script creates the roles and database on first start) → `migrate` (one-shot, owner role) → `api`, `worker`, `scheduler` → `caddy` (HTTPS for `SEO_PUBLIC_HOST`).

Create the first administrator once:
```bash
docker compose -f deployment/docker-compose.yml --env-file deployment/.env run --rm \
  -e SEO_DATABASE_URL="postgres://seo_owner:${SEO_OWNER_PASSWORD}@postgres:5432/seo" \
  -e SEO_BOOTSTRAP_PASSWORD='...' migrate \
  seo-cli bootstrap --email you@example.com --name "Your Name" --org-name "Agency" --org-slug agency
```
After that, the bootstrap command refuses to run again. Add further users through `POST /api/v1/admin/users`.

## Without Docker
```bash
ADMIN_URL=postgres://postgres:...@db/postgres DB_NAME=seo OWNER_PASSWORD=... APP_PASSWORD=... WORKER_PASSWORD=... \
  ./scripts/setup-db.sh
SEO_DATABASE_URL=postgres://seo_owner:...@db/seo seo-cli migrate
SEO_DATABASE_URL=postgres://seo_app:...@db/seo     SEO_MASTER_KEY=... seo-api
SEO_DATABASE_URL=postgres://seo_worker:...@db/seo  SEO_MASTER_KEY=... seo-worker
SEO_DATABASE_URL=postgres://seo_worker:...@db/seo  seo-scheduler
```
The API refuses to start as a superuser or `BYPASSRLS` role. The worker and scheduler refuse to start without `BYPASSRLS`.

## Release notes: production hardening (2026-12-12)
Branch `claude/seo-production-hardening`. Not yet merged or deployed. Steps for whoever deploys it:

1. **Back up the database first** (see Backups below).
2. **Migration:** `20261215000001_evidence_and_verification.sql` adds `crawl_pages.sitemap_url`, `crawl_pages.observations` (jsonb) and `findings.times_seen`. It only adds columns (two nullable, one with a default), so existing rows stay valid. With Docker Compose the one-shot `migrate` service applies it; without Docker run `seo-cli migrate` as the owner role before restarting the services.
3. **Engine:** rebuild the image and restart `api`, `worker` and `scheduler` together, so the worker writes the new columns and the API reads them.
4. **Crawler settings** (optional, per crawl settings): `max_retries` (0-5, default 2), `retry_backoff_ms` (100-30 000, default 2 000), `request_timeout_ms` (1 000-60 000; unset keeps the fetcher default). The defaults suit most sites. Keep retries low on fragile sites.
5. **Web app (`web/`):** add to `.env` (examples in `web/.env.example`):
   - `SEO_REPORT_TIMEZONE` (default `Africa/Dar_es_Salaam`)
   - `SEO_REPORT_BRAND_NAME`, `SEO_REPORT_BRAND_URL`, `SEO_REPORT_BRAND_ACCENT` (`#rrggbb`)

   Then `composer install --no-dev --optimize-autoloader`, `npm ci && npm run build`, `php artisan config:cache`.
6. **Check after deploy:**
   - `GET /health/ready` returns OK.
   - Run one small crawl and open the report: counts, "Fix these first" order and the time zone look right.
   - Download the PDF from a scan page: branded header, page numbers, no `127.0.0.1` or browser header.
   - `GET .../report?format=pdf` returns `application/pdf`; a bad `tz` or `brand_accent` returns 400.

**Not verified before this release:** the Laravel test suite and the JS build (the PHP and JS dependencies were not installed in the build environment), and crawls against live sites.

**Before merging, install the web app's dependencies and run its checks** (on a development machine, from `web/`):
```bash
cd web
composer install            # PHP packages, including the test tools
npm ci                      # JS packages from package-lock.json
php artisan test            # Laravel tests, including the new PDF download tests
npm run build               # builds the React pages into public/build
```
On the server use `composer install --no-dev --optimize-autoloader` instead, so the test tools are not installed in production.

**Behaviour changes to expect:**
- `pages_checked` now counts URLs that answered with any HTTP status.
- The first crawl of a project is labelled as the baseline. Errors read "observed once" until a later crawl sees them again.
- A finding is only marked fixed when a recheck reads the page (status below 500 and not 429). Failed or throttled fetches never resolve findings.
- Unrecorded crawl counters show "not recorded" instead of 0.

**Rollback:** redeploy the previous image and web build. The new columns can stay; the old code ignores them.

## Scaling
- **Workers:** run more `seo-worker` processes; each claims with `SKIP LOCKED`.
- **API:** stateless apart from in-memory rate-limit buckets; run several instances behind Caddy.
- **Scheduler:** safe to run two (advisory-lock leader plus idempotent ticks); one is enough.

## Health and metrics
`/health/live` (process), `/health/ready` (database), `/metrics` (Prometheus; blocked at Caddy, scrape `api:8080/metrics` from the internal network).

## Backups
- **Database:** `pg_dump -Fc -U postgres seo > seo-$(date +%F).dump` daily, plus WAL archiving if a recovery point objective under 24 hours is required. Store dumps off-host and encrypted.
- **Master key:** back up `SEO_MASTER_KEY` (and any retired keys) **separately** from the database dumps. Without it, stored agent secrets cannot be decrypted, and agents would need to re-enroll.

## Restore
```bash
createdb -U postgres -O seo_owner seo_restore
psql -U postgres -d seo_restore -f deployment/postgres/database-grants.sql
pg_restore -U postgres -d seo_restore --no-owner --role=seo_owner seo-YYYY-MM-DD.dump
SEO_DATABASE_URL=postgres://seo_owner:...@db/seo_restore seo-cli migrate   # applies anything newer
```
Then point the services at the restored database. **Status:** this procedure has not yet been rehearsed end to end. A restore drill is scheduled for Phase 7 and must be recorded in `docs/progress.md` before it is relied on.

## Master key rotation
1. Generate a new key and set `SEO_MASTER_KEY` to it and `SEO_MASTER_KEY_ID=k2`. Move the old one to `SEO_RETIRED_KEYS=k1:<old>`.
2. New secrets are encrypted with `k2`, and old ones still decrypt with `k1`.
3. Agents rotate their credentials (`/api/v1/agents/credentials/rotate`) over time. Once no `agent_credentials.encryption_key_id = 'k1'` remains active, remove `k1`.

## Emergency stop
- Global: `PUT /api/v1/admin/emergency-stop {"active": true}` (platform admin).
- Organization: `PATCH /api/v1/orgs/{org_id} {"emergency_stop": true}` (owner).
- Project: `PATCH /api/v1/orgs/{org_id}/projects/{id} {"emergency_stop": true}`.

Agents receive the combined flag in every heartbeat response. Phase 1 has no change-execution path yet. From Phase 5, execution checks the flag server-side before dispatching any change.
