# Website reports (API guide for the dashboard)

All report endpoints are read-only and need `projects.read`. They are built from stored data and fetch nothing from the website.

| Endpoint | Use |
|---|---|
| `GET /api/v1/orgs/{org}/websites/{website}/report` | Small overview card: latest crawl, open counts per severity, top 10 actions, basis sentence. |
| `GET /api/v1/orgs/{org}/websites/{website}/report/full` | Complete report as JSON (`SiteReport`, `schema_version` 1). The main source for a report page. |
| `…/report/full?format=pdf` | A4 PDF, always sent as a file. Drawn by the engine (`crates/report/src/pdf.rs`, no browser and no new dependency), so it has its own header, footer and page numbers and no browser print header. Optional `brand_name`, `brand_url` (http(s) only) and `brand_accent` (`#rrggbb`). |
| `…?tz=+03:00` | Any format: prints times with this UTC offset (default UTC). Stored data stays in UTC. 400 for anything that is not an offset between -14:00 and +14:00. |
| `…/report/full?format=html` | Self-contained printable HTML (no scripts; served with a sandboxing CSP). Add `&download=true` for a file. |
| `…/report/full?format=markdown` | Markdown for tickets or documents. Crawled text is escaped. |
| `GET …/websites/{website}/action-plan?limit=N` | The ranked fix list on its own (1-100 items). |
| `GET …/pages/{page}` | Per-page report: latest snapshot plus that page's open findings. |
| `GET …/websites/{website}/findings?status=&severity=&category=&rule_id=&page_id=` | Drill-down list behind any count in the report. |

## `SiteReport` sections, in display order

| Field | Content | Suggested UI |
|---|---|---|
| `summary.headline` | One sentence derived only from the numbers. | Banner |
| `health` | Technical SEO Health (see below): `score` 0-100 or `null`, `band`, `label`, `crawl_status` (`complete`, `partial`, `unavailable`), `crawl_status_label`, `crawl_note` (why), `pages_checked`, `factors[]` (largest first, with `rule_id`, `area_label`, `points`, `observed`, `shares_root_cause`), `areas[]`, `ceiling`, `not_rechecked`, `limitations[]`, `method[]`, `disclaimer`. | Score card at the top: number, written band, pages checked and crawl status side by side, factors linking to the findings, "How this score works". Never colour alone. |
| `insights` | Plain-language notes: `caveats[]` (counts real but inflated by a partial crawl, e.g. orphan pages), `fixes[]` (practical speed and crawling fixes from the measurements, biggest first: page cache / slow answers, heavy HTML, image dimensions, translated titles, crawler rate limit), `tool_speed` (how fast the check was, unchanged pages, timing sample size), `rerun` (when the page limit stopped the crawl: text and `suggested_max_pages`). Each note is left out when its data is missing. | "Read with care" box next to the counts; numbered fix list; offer a bigger re-check |
| `summary.*` | `pages_checked` (URLs that answered with any HTTP status in the latest crawl), `pages_with_serious_issues` (at least one critical or high finding), `pages_with_any_issue`, `share_without_serious_issues` (0-1 ratio; not a score), open finding counts (occurrences, not pages), `issue_groups` (kinds of issue), `baseline` (true for the first analysed crawl: nothing is new or fixed yet), changes since the previous crawl, active incidents. Pages and findings are different units; never add them. | KPI tiles |
| `basis` | `statement`, crawl metadata, `complete`, `limitations[]`, `crawl_activity` (discovered, requested, answered, failed, analysed, skipped, retries, recovered, slow-down answers, rendering). A counter an older crawl did not record is `null`, never 0: show "not recorded". | Always visible under the KPIs. Never hide the limitations. |
| `timezone` | Label and offset used to print times (from `tz`). | Use for every displayed time. |
| `tool_configuration` | Settings of this tool to change for the next crawl (page budget reached, external links off, retries off, rate limiting met, Search Console not connected). Not website fixes. | Separate box |
| `quick_wins` | At most 5 low-effort items of medium severity or higher. | Checklist |
| `action_plan` | Top 15 rule groups ranked as described in `audit-rules.md` (group, severity, confidence, pages; effort breaks ties). Each has `recommendation`, `impact`, `effort`, `affected` (findings), `affected_pages`, `confidence`, `priority_tier`, `priority_label`, `priority_reason` (why it sits there), `depends_on`/`dependent` (related findings: the same URL or response has its own finding; counted once in the health score, never called a confirmed cause), `reproduced`/`observed_once`/`persistent`, `example_urls` and `example_evidence` (up to 5 `{url, evidence}` objects). Show `confidence` as words, never as a percentage: 0.95 and above is "confirmed", 0.75 and above "likely", lower "needs checking". These are rule-based labels, not statistical probabilities. `action_plan_total` is the number of groups; `all_issue_groups` lists every one in the same order. | Cards; say "showing N of M"; link to findings filtered by `rule_id` |
| `changes` | Findings opened, resolved or regressed by the latest crawl (up to 50, most severe first). "Resolved" means the page was read again and the finding was no longer seen; show it as "no longer seen". | Diff list |
| `findings.by_category` | Per category: severity totals plus rules with affected counts. `label` is display-ready. | Table + accordion |
| `findings.by_classification`, `by_status` | Counts. | Small charts |
| `worst_pages` | Top 10 pages by severity-weighted open findings. | Table linking to the page report |
| `coverage` | Status classes, skip reasons, indexability and sitemap counts (`html_ok`, `indexable` and `non_indexable` count loaded 2xx HTML pages only; `error_pages`, `redirects` and `no_answer` count the rest, so the totals add up), depth histogram, response-time percentiles (every 2xx page fetched by the crawl, changed or not; 304 answers, redirect chains and failures excluded). | Bars / histogram |
| `link_structure` | PageRank leaders, orphan and deep page counts, top 10 internal-link suggestions. | Table |
| `monitoring` | Monitors with 30-day up ratio, plus incidents (active or resolved in the last 30 days). | Status list |
| `search` | Present when a Search Console property is linked and has data. Contains `source` ("Google Search Console"), the last 28 final days compared with the 28 days before (clicks, impressions, CTR, position), the top 10 open search opportunities, and `notes`. | KPI tiles plus an opportunity list; show `notes` |
| `trend` | One point per analysed crawl (up to 12): new, fixed and came-back counts, and open counts per severity after the crawl (`null` for crawls analysed before this was recorded). | Line or bar chart |

## Technical SEO Health

A 0-100 summary of the technical findings observed in the latest analysed
crawl. It is a starting point for prioritising work, not an SEO standard and
not a Google score: it does not predict rankings or traffic, and a strong
score does not mean every page is healthy. The formula is documented in
`crates/report/src/health.rs`; in short:

- 100 points split by area: availability and indexing 45, internal links 25,
  content 15, performance 10, other checks (accessibility, security) 5. An
  area never loses more than its points.
- Per rule with current findings: `area points × severity (critical 1, high
  0.7, medium 0.4, low 0.15, info 0) × certainty (error 1, best practice 0.8,
  heuristic 0.5, experimental 0.25) × prevalence (√ share of checked pages,
  at least 0.1; 1 for site-wide rules)`. In a partial crawl, orphan and
  click-depth rules count half again.
- Shared root cause: the share of a rule's findings caused by another current
  rule (`depends_on`, e.g. broken links to a page that answers 503) counts a
  quarter.
- Within an area penalties combine as `points × (1 − Π(1 − penaltyᵢ/points))`.
- Ceilings: any confirmed critical problem, or confirmed high availability or
  indexing errors on 20%+ of checked pages, keep the score at 49 or below; on
  5%+ at 79 or below.
- Bands: 80-100 Strong foundation, 50-79 Needs improvement, 0-49 Needs
  attention.
- Only findings observed in the latest crawl count; older findings that could
  not be rechecked are reported in `not_rechecked`, never counted.
- No score (`score: null`, "Score unavailable") without an analysed, finished
  crawl with at least one page of readable HTML; failed, stopped and
  unanalysed crawls get none.

The crawl status is shown beside the score: "Complete crawl" (finished within
its scope, which does not prove every page was found), "Partial crawl" (with
the reason, e.g. the page limit and how many sitemap pages were not checked)
or "Score unavailable". All weights and thresholds are initial values.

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
