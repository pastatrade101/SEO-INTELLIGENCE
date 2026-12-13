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

Latest release hand-over (what changed, steps, checks, rollback): [deploy-2026-12-13.md](deploy-2026-12-13.md).

## The SEO Check web app (`seo-web`)
The compose file also builds and runs the Laravel app in `web/` (`deployment/docker/web.Dockerfile`: FrankenPHP,
PHP 8.4, as www-data on port 8080). It serves the public host and forwards `/api/*` and `/health/*` to the engine,
so the engine itself is never published.

- **Secrets:** `web/.env` is read by compose as environment variables (`env_file`); it is never copied into an
  image. The compose file overrides it with `APP_ENV=production`, `APP_DEBUG=false`, `APP_URL=https://$SEO_PUBLIC_HOST`,
  `SEO_API_URL=http://seo-intelligence-api:8080` and SQLite at `/app/storage/database.sqlite` (volume `web_storage`).
  The engine is reached by its alias `seo-intelligence-api`, never `api`: on a shared network other projects'
  containers are also called `api`.
- **Engine account:** `SEO_API_EMAIL` / `SEO_API_PASSWORD` must be an engine user (the bootstrap administrator
  works), and that user's organization needs one active project: the app adds every checked website to it.
- **Start-up:** each start runs `php artisan migrate --force` and `php artisan optimize`, then FrankenPHP.
- **Nothing kept for long:** the app is public, so it deletes each check `SEO_KEEP_HOURS` after it finished
  (default 24; `0` keeps everything). A shell loop in the entrypoint runs `php artisan seo:prune` at start and then
  hourly. It deletes the `scans` rows and, through `DELETE /api/v1/orgs/{org}/websites/{id}`, the engine website
  with its crawls, pages, snapshots and findings, once every check of that site is past the keep time. A site
  with a crawl still running is skipped and tried again the next hour. Quote requests are kept (their link to
  the check is cleared): they are leads the visitor chose to send. Old report links go to the start page with
  a "That report has been deleted" note; the visitor's recent list lives only in their browser.

## Behind a shared Caddy (the Makutano server)
On a host that already runs Caddy on ports 80/443, add `deployment/docker-compose.shared-caddy.yml`. It leaves the
bundled Caddy out and puts only `seo-web` on the external network (default `makutano-net`, alias
`seo-intelligence-web`):

```bash
docker compose -f deployment/docker-compose.yml -f deployment/docker-compose.shared-caddy.yml \
  --env-file deployment/.env up -d --build
```

The shared Caddy then needs one block (back it up, validate, reload):

```caddy
seo.pastatrade101.com {
    encode zstd gzip
    @metrics path /metrics
    respond @metrics 404
    reverse_proxy seo-intelligence-web:8080
}
```

Live since 12 December 2026 at https://seo.pastatrade101.com: code in `/home/makutano/app/services/seo-intelligence`
on `194.163.139.108` (SSH port 2807, user `makutano`), synced by rsync from the Mac. Both `.env` files sit
next to the code with mode 600 and are never synced by the code rsync.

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
- `pages_checked` now counts URLs that answered with any HTTP status. In the report this is shown as answered URLs, and "Pages that loaded" counts 2xx HTML pages only.
- The first crawl of a project is labelled as the baseline. Errors read "observed once" until a later crawl sees them again.
- A finding is only marked fixed when a recheck reads the page (status below 500 and not 429). Failed or throttled fetches never resolve findings.
- Unrecorded crawl counters show "not recorded" instead of 0.

**Second round on this branch (503 handling, parallel crawl, report review):** no new migration. Deploy the same way (rebuild the engine, restart `api`, `worker` and `scheduler` together, rebuild the web app). Also:
- Add `SEO_MAX_CRAWL_MINUTES` to the web app's `.env` (default 60, 1-1440). A crawl that runs longer stops with reason `time_budget` and keeps what it checked.
- Crawl settings can now be set through the API (`PATCH` website `crawl_config`): `concurrency_per_host` 1-16 (the delay is shared, so 8 parallel requests with a 1 s delay still means about one request per second on average), `max_retries`, `retry_backoff_ms`, `request_timeout_ms` (default page timeout is now 20 s) and `max_crawl_minutes`. Out-of-range values return 422.
- A host that keeps answering with errors gets fewer retries and a gently longer gap, so a site full of 503 pages no longer stalls the crawl.
- A crawl whose job fails for good (or panics) is now marked `failed` with reason `engine_error` instead of staying `running`.
- Report coverage changed meaning: "Pages that loaded" counts 2xx HTML pages only; error answers, redirects and no-answer URLs are listed separately so the numbers add up. Indexable counts use loaded pages only.
- Reports show up to 4 lines of evidence per example URL, confidence as words (confirmed, likely, needs checking) and explain what "fixed" means. `GET .../report?details_url=https://...` adds a link to the full findings; the web app passes its scan results page.
- The engine's PDF is now tagged (PDF 1.7, structure tree, reading order, link annotations, language set) with text no smaller than 8 pt.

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
