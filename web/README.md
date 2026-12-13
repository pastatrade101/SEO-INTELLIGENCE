# SEO Check (web app)

A Laravel front end for the Rust SEO engine in this repository. Type a website address, watch the check run live, and read the results in plain language.

Laravel does no crawling or analysis. Every check runs in the engine (`seo-api`, `seo-worker`), which the app calls over its HTTP API with one service account.

## Stack

- **Laravel 13** keeps the routes, the engine client (`app/Services/SeoEngine.php`) and the report helpers (`app/Support`).
- **Inertia.js + React 19** draw the pages (`resources/js/pages`). The controller passes the engine's report and the prepared panels as page props; there is no separate JSON API for the pages.
- **shadcn/ui** style components (`resources/js/components/ui`) on **Tailwind CSS 4**, with the "Lab Results" theme in `resources/css/app.css`.
- **Apache ECharts** for the charts (trend, answers by status, click depth) and **AG Grid Community** for the tables you sort and filter (fix list, all issues, pages, links, search opportunities, recent checks).

## How it works

1. **Start** (`POST /scans`): the address is normalised and its redirects are followed (headers only) to find the address the site really uses, for example `https://www.example.com`. Private-network addresses are refused. The app finds or creates the engine website for that host, sets the page limit and starts a crawl.
2. **Progress** (`/scans/{id}`): the page asks `/scans/{id}/status` every 1.5 s. The answer comes from the engine's crawl record:
   - the current step: connecting, robots.txt and sitemaps, pages, outbound links, analysis;
   - pages found, checked, failed and skipped;
   - the addresses being fetched right now.
   The bar never moves backwards. When the analysis is stored, the page opens the results.
3. **Results** (`/scans/{id}/results`): the engine's `report/full` JSON, laid out like a lab report:
   - **Results**: each measurement (pages with a serious problem, broken pages, redirects, response times, sitemap gaps, orphan and deep pages) beside SEO Check's healthy range, with an H flag when it is above the range (`ReportView::panel()`). The ranges are rules of thumb, not Google rules; the response-time ranges follow web.dev's server response guidance.
   - **Interpretation**: the verdict, open issues by severity and the share of pages with no serious issue (labelled as a share, not a score).
   - **Recommended follow-up**: the ranked fix list; picking a row shows what to do, why it matters and example pages.
   - **Trend** of open issues across checks, and **Method**: the basis statement and every limitation.
   - Tabs for all issues, changes, pages, crawl details, links, search data (when Search Console is linked), alerts and a glossary.
   Print/PDF uses the browser. "Download" is the engine's own Markdown export. Crawled addresses are shown as text and linked only when they are http(s).

4. **Request a quote** (`POST /scans/{id}/quote`): every results page offers to fix what the check found. A "Request a quote" button in the header, a button on the verdict card, a "Get a quote for this fix" button on each fix and a bar on phones all lead to one short form: the problems found (each with what fixing it gives the site, already ticked), name, e-mail and an optional phone number. The request is saved in the `quote_requests` table and e-mailed to you through Resend, with Reply-To set to the person, their chosen issues, the report result and a link to the report. They get a short copy and a thank-you screen. If a WhatsApp number is set, a WhatsApp button opens a chat with the site and its issues already typed.

The `scans` table (SQLite) only lists the checks started here. Crawls and findings live in the engine's PostgreSQL.
Both are deleted `SEO_KEEP_HOURS` (default 24) after a check finishes: `php artisan seo:prune` does it, hourly in
the Docker image. Run it by hand when developing.

## Run it locally

Requirements: PHP 8.4+ (the locked Symfony 8 packages need it), Composer, Node 20+, and the engine running (see `../docs/deployment.md`): `seo-api` on port 8080 plus `seo-worker`.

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

For quote requests, set these too (requests are saved even before e-mail is set up):

```dotenv
SEO_CONTACT_NAME="Your name"            # "Ask <name> for a quote"
SEO_CONTACT_EMAIL=you@example.com       # where requests arrive
SEO_CONTACT_WHATSAPP=+255712345678      # optional WhatsApp button
RESEND_API_KEY=re_...
SEO_QUOTE_FROM="SEO Check <quotes@yourdomain.com>"   # a domain verified in Resend
SEO_QUOTE_SEND_COPY=true                # e-mail the person a copy
SEO_QUOTE_REPLY_TIME="within 24 hours"  # optional promise shown after sending
```

Run `php artisan migrate` after pulling, for the `quote_requests` table.

Each check sets the website's page limit and parallel requests. Its other crawl settings in the engine (delays, schedule, kept query parameters) are left as they are.

Serve it with several PHP workers, so the progress requests don't queue behind each other:

```bash
cd public && PHP_CLI_SERVER_WORKERS=4 php -S 127.0.0.1:8000 ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php
```

Then open http://127.0.0.1:8000.

While changing the pages, run `npm run dev` next to the PHP server for hot reload; `npm run build` writes the production files to `public/build`.

## Deploy

In Docker the app runs as the `seo-web` service of `../deployment/docker-compose.yml` (FrankenPHP, PHP 8.4), with
`.env` passed in as environment variables. See "The SEO Check web app" in `../docs/deployment.md`. It is live at
https://seo.pastatrade101.com.

## Tests

```bash
php artisan test
```

Run `npm run build` first: the pages load the built files.

The unit tests cover the progress steps and percentage, path shortening, the glossary and the Results panel. The feature tests cover the home page, address validation, the progress and results pages (with a faked engine and the sample report in `tests/Fixtures/report.json`) and the page shown when the engine is down. None of them call a real engine.
