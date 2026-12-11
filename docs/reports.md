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
| `coverage` | Status classes, skip reasons, indexability and sitemap counts, depth histogram, response-time percentiles (fresh fetches only). | Bars / histogram |
| `link_structure` | PageRank leaders, orphan and deep page counts, top 10 internal-link suggestions. | Table |
| `monitoring` | Monitors with 30-day up ratio, plus incidents (active or resolved in the last 30 days). | Status list |
| `trend` | One point per analysed crawl (up to 12): new, fixed and came-back counts, and open counts per severity after the crawl (`null` for crawls analysed before this was recorded). | Line or bar chart |

## Rules for any UI that shows these numbers
- Show `basis.statement` and `basis.limitations` with the report. The numbers are crawl observations, not rankings or traffic.
- Label `share_without_serious_issues` as what it is: the share of checked pages with no open critical or high finding. Do not present it as an "SEO score".
- `heuristic` and `experimental` findings should look visibly different from `error` findings.
- Page titles, URLs and anchor texts come from crawled websites and are untrusted. Render them as text, never as HTML.
