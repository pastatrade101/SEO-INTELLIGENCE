# SEO Check (web app)

A Laravel front end for the Rust SEO engine in this repository. Type a website address, watch the check run live, and read the results in plain language.

Laravel does no crawling or analysis. Every check runs in the engine (`seo-api`, `seo-worker`), which the app calls over its HTTP API with one service account.

## How it works

1. **Start** (`POST /scans`): the address is normalised and its redirects are followed (headers only) to find the address the site really uses, for example `https://www.example.com`. Private-network addresses are refused. The app finds or creates the engine website for that host, sets the page limit and starts a crawl.
2. **Progress** (`/scans/{id}`): the page asks `/scans/{id}/status` every 1.5 s. The answer comes from the engine's crawl record:
   - the current step: connecting, robots.txt and sitemaps, pages, outbound links, analysis;
   - pages found, checked, failed and skipped;
   - the addresses being fetched right now.
   The bar never moves backwards. When the analysis is stored, the page opens the results.
3. **Results** (`/scans/{id}/results`): the engine's `report/full` JSON, shown as:
   - a verdict, key facts and a ranked fix list with short page paths;
   - changes since the previous check, all issues by area, crawl details and internal links;
   - a glossary of the terms the report uses.
   Print/PDF uses the browser. "Download (Markdown)" is the engine's own export.

The `scans` table (SQLite) only lists the checks started here. Crawls and findings live in the engine's PostgreSQL.

## Run it locally

Requirements: PHP 8.3+, Composer, Node 20+, and the engine running (see `../docs/deployment.md`): `seo-api` on port 8080 plus `seo-worker`.

```bash
cd web
composer install
npm install && npm run build
cp .env.example .env && php artisan key:generate
php artisan migrate
```

Set the engine connection in `.env`:

```dotenv
SEO_API_URL=http://127.0.0.1:8080
SEO_API_EMAIL=...        # an engine user who may manage projects
SEO_API_PASSWORD=...
SEO_ORG_ID=              # optional; empty = the account's first organization
SEO_PROJECT_ID=          # optional; empty = that organization's first active project
SEO_PARALLEL_REQUESTS=4  # pages fetched at once from the checked site, 1-8
```

Each check sets the website's page limit and parallel requests. Its other crawl settings in the engine (delays, schedule, kept query parameters) are left as they are.

Serve it with several PHP workers, so the progress requests don't queue behind each other:

```bash
cd public && PHP_CLI_SERVER_WORKERS=4 php -S 127.0.0.1:8000 ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php
```

Then open http://127.0.0.1:8000.

## Tests

```bash
php artisan test
```

The unit tests cover the progress steps and percentage, path shortening and the glossary. The feature tests cover the home page and address validation. None of them call the engine.
