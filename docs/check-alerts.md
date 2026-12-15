# Check alerts: who checks a site on SEO Check, and why

The public check form asks one question before a check starts: **What brings you here?**
The answer is required. It takes one tap and has five choices:

| key | label |
| --- | --- |
| `own_site` | Improve my own website |
| `new_site` | Planning a new website or a redesign |
| `client_site` | Checking a client’s website |
| `competitor` | Looking at a competitor |
| `curious` | Just curious |

The choices live in `App\Models\CheckLog::INTENTS`. A re-check ("Check again") keeps the first answer.

## What is kept

- `scans.intent` stores the answer while the check is kept. Like the check itself, seo:prune deletes it after the keep time (24 h).
- `check_log` keeps one row per check:
  - the site address and host, the answer, the page limit, the JavaScript option and whether it was a re-check;
  - how the check ended: status, verdict, pages and serious issues, copied from the scan as it changes.
  - It never holds the report. seo:prune deletes rows older than `SEO_CHECK_LOG_MONTHS` (default 12).
- The form says so: "We keep the site address and this answer. The report itself is still deleted after 24 hours."

## Phone alert

When a new check starts, every admin's phone gets an alert through Makutano Connect. It is sent after the visitor's page has been answered (`defer`), so a slow or failing Connect never delays or breaks a check.

- Title: `New check: example.com`
- Body: `Planning a new website or a redesign · https://example.com`, or `Again · …` for a re-check
- topic `SEO_CHECK_ALERT_TOPIC` (default `enquiries`), target `{type: SEO_CHECK_ALERT_TARGET (default lead), id: <check_log ulid>}`, tag `seo-check-<ulid>`
- `SEO_CHECK_ALERTS=false` turns alerts off; checks are still logged.
- Needs `MAKUTANO_CONNECT_KEY`, the same key mail alerts use.

Connect accepts only its own topics (enquiries, quotes, chats, mail) and targets (lead, quote, chat, mail_thread, mail_inbox). It refuses anything else with a 422. So checks go out as an enquiry with target `lead`. The app opens the check when the site has `checks.view` and no Leads tab.

To give checks a type of their own:
1. Add it to `SITE_APP_TARGETS` (and a topic to `SITE_APP_TOPICS` if wanted) in makutano-connect, and deploy Connect.
2. Set the env values here. No portal code change is needed.

Phones sign up for the topics `mail` and the check topic (`Push::topics()`) whenever the app registers again, on start or sign-in.

## Phone app API

Bearer token as for mail. `/auth/me` permissions: `["mail.view","mail.send","checks.view"]`.

`GET /api/checks?q=&intent=&page=&limit=` (limit up to 100, default 30), newest first:

```json
{ "items": [Check], "pagination": { "page": 1, "totalPages": 3, "total": 71 },
  "counts": { "today": 4, "week": 19 },
  "intents": [{ "key": "own_site", "label": "Improve my own website" }] }
```

`GET /api/checks/{id}` returns one Check. An unknown id gets 404 `not_found`.

Check:

```json
{ "id": "01J…", "url": "https://example.com", "host": "example.com",
  "intent": "new_site", "intent_label": "Planning a new website or a redesign",
  "again": false, "javascript": false, "max_pages": 100,
  "status": "running|done|failed|cancelled", "verdict": "Mostly healthy",
  "pages_checked": 42, "serious_issues": 3,
  "started_at": "…", "finished_at": "…",
  "report": { "url": "https://seo.pastatrade101.com/scans/…/results", "pdf": "…|null", "kept_until": "…" } }
```

`report` is `null` once seo:prune has deleted the check.

A visitor may leave before their check ends. These ask the engine how a still-running check ended, and the result reaches the log through the scan's update:
- `GET /api/checks` refreshes the running checks, as the admin Checks page does;
- `GET /api/checks/{id}` refreshes that one check;
- seo:prune refreshes a check before it deletes it.

An engine that is down stops the refresh at the first error, and the last known state is answered.

## Admin

The admin Checks page shows the answer under each site while the check is kept.
