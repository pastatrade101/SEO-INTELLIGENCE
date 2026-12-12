# Website reports (API guide for the dashboard)

All report endpoints are read-only and need `projects.read`. They are built from stored data and fetch nothing from the website.

| Endpoint | Use |
|---|---|
| `GET /api/v1/orgs/{org}/websites/{website}/report` | Small overview card: latest crawl, open counts per severity, top 10 actions, basis sentence. |
| `GET /api/v1/orgs/{org}/websites/{website}/report/full` | Complete report as JSON (`SiteReport`, `schema_version` 1). The main source for a report page. |
| `…/report/full?format=html` | Self-contained printable HTML (no scripts; served with a sandboxing CSP). Add `&download=true` for a file. Print to PDF from the browser. |
| `…/report/full?format=markdown` | Markdown for tickets or documents. Crawled text is escaped. |
| `GET …/websites/{website}/action-plan?limit=N` | The ranked fix list on its own (1-100 items). |
| `GET …/pages/{page}` | Per-page report: latest snapshot plus that page's open findings. |
| `GET …/websites/{website}/findings?status=&severity=&category=&rule_id=&page_id=` | Drill-down list behind any count in the report. |

## `SiteReport` sections, in display order

| Field | Content | Suggested UI |
|---|---|---|
| `summary.headline` | One sentence derived only from the numbers. | Banner |
| `summary.*` | Pages checked, pages with critical/high issues, `share_without_serious_issues` (0-1 ratio; not a score), open counts, changes since the previous crawl, active incidents. | KPI tiles |
| `basis` | `statement`, crawl metadata, `complete`, `limitations[]`. | Always visible under the KPIs. Never hide the limitations. |
| `quick_wins` | At most 5 low-effort items of medium severity or higher. | Checklist |
| `action_plan` | Top 15 rule groups ranked by `priority_score`, each with `recommendation`, `impact`, `effort`, `affected` and `example_urls`. | Cards; link to findings filtered by `rule_id` |
| `changes` | Findings opened, resolved or regressed by the latest crawl. | Diff list |
| `findings.by_category` | Per category: severity totals plus rules with affected counts. `label` is display-ready. | Table + accordion |
| `findings.by_classification`, `by_status` | Counts. | Small charts |
| `worst_pages` | Top 10 pages by severity-weighted open findings. | Table linking to the page report |
| `coverage` | Status classes, skip reasons, indexability and sitemap counts, depth histogram, response-time percentiles (every 2xx page fetched by the crawl, changed or not; 304 answers, redirect chains and failures excluded). | Bars / histogram |
| `link_structure` | PageRank leaders, orphan and deep page counts, top 10 internal-link suggestions. | Table |
| `monitoring` | Monitors with 30-day up ratio, plus incidents (active or resolved in the last 30 days). | Status list |
| `search` | Present when a Search Console property is linked and has data. Contains `source` ("Google Search Console"), the last 28 final days compared with the 28 days before (clicks, impressions, CTR, position), the top 10 open search opportunities, and `notes`. | KPI tiles plus an opportunity list; show `notes` |
| `trend` | One point per analysed crawl (up to 12): new, fixed and came-back counts, and open counts per severity after the crawl (`null` for crawls analysed before this was recorded). | Line or bar chart |

## Search Console endpoints (tag `search`)

| Endpoint | Use |
|---|---|
| `POST /api/v1/orgs/{org}/google/connections/authorize` `{label}` | Needs `org.manage`. Returns `authorization_url`; send the browser there. Google returns the browser to `/api/v1/integrations/google/callback`, which shows a short page. Then poll the connection until `status` is `active`. |
| `GET …/google/connections`, `GET/DELETE …/google/connections/{id}` | Status (`pending`, `active`, `needs_reauth`, `failed`) with `last_error`, and `available_sites`. Deleting removes the stored token and all synced data. |
| `POST …/google/connections/{id}/refresh-sites` | Re-list properties, for example after adding one in Search Console. |
| `PUT …/websites/{website}/search-console` `{connection_id, site_url, history_days?, sync_enabled?}` | Link a property and start the first sync. 422 if the account cannot read the property or the property does not cover the website. |
| `GET …/websites/{website}/search-console` | Property, last 10 sync runs, Search Console sitemaps and `latest_data_date`. `DELETE` unlinks the property. |
| `POST …/websites/{website}/search-console/sync` | Sync now (202). 409 if a sync is running or the connection needs re-authorization. |
| `GET …/websites/{website}/search/performance?days=28&limit=25` | Totals, the previous period and the change between them, a daily series, and top pages, queries, countries, devices and search appearances, each compared with the previous period. Always show `notes`. |
| `GET …/websites/{website}/search/opportunities?order=score\|detected&status=&kind=` | Ranked open opportunities (default), or all of them cursor-paginated. Each has `title`, `recommendation`, `evidence` (observed numbers, baseline, `score_basis`) and `score`. |
| `PATCH …/search-opportunities/{id}` `{status: open\|dismissed\|done}` | Track what was acted on. |

Search figures are observed Google data. Label them as such. Opportunity scores are estimates or relative weights, as `evidence.score_basis` states. Never present them as forecasts.

## Rules for any UI that shows these numbers
- Show `basis.statement` and `basis.limitations` with the report. Findings are crawl observations; search figures (when present) are observed Search Console data for the stated period.
- Label `share_without_serious_issues` as what it is: the share of checked pages with no open critical or high finding. Do not present it as an "SEO score".
- `heuristic` and `experimental` findings should look visibly different from `error` findings.
- Page titles, URLs and anchor texts come from crawled websites and are untrusted. Render them as text, never as HTML.
