# ADR 0007: Google Search Console integration

Status: accepted (2026-12-11)

## Context
Phase 3 needs Search Console data (clicks, impressions, CTR, position by
date, page, query, country, device and search appearance, plus sitemaps) to
find search opportunities. The integration has to keep Google credentials
safe, respect quotas, deal with Google's data delay, and avoid presenting
estimates as observed data.

## Decision
- **OAuth 2.0 authorization code with PKCE (S256)**, read-only scope
  `webmasters.readonly`, `access_type=offline`.
  - The API never calls Google. `POST .../google/connections/authorize`
    stores a hashed, single-use `state` (10 minutes) with the encrypted PKCE
    verifier in `google_oauth_states`. This is a global table without RLS,
    like `agent_credentials`, because the browser redirect carries no
    session.
  - `GET /api/v1/integrations/google/callback` consumes the state. It checks
    that the starting user may still manage the organization, stores the
    code encrypted, and queues `google.connect`.
  - The worker exchanges the code, stores the refresh token encrypted
    (AES-256-GCM, AAD = connection id), deletes the code and verifier, and
    lists the account's properties.
- **Linking.** A website can be linked to one property. The property must be
  readable by the connected account (not `siteUnverifiedUser`) and must cover
  the website's primary or attached domain.
- **Sync** (`gsc.sync`, daily from `ops.dispatch`, or on request):
  - Requests only `dataState=final` data, up to *today − 3 days*.
  - The first sync imports `history_days` (default 90, at most 480).
  - Later syncs re-fetch the last 3 stored days.
  - Data is fetched in 30-day windows, each stored in one transaction that
    replaces the window, so a re-sync never duplicates rows.
  - Tables:
    - `gsc_daily`: property totals, which include anonymized queries;
    - `gsc_page_daily`;
    - `gsc_query_daily` (page + query);
    - `gsc_dimension_daily`: country, device, search appearance.
  - Position is stored as `position × impressions`, so any period can be
    re-aggregated exactly.
  - Requests are paced. 429 and quota errors are retried with backoff.
  - A revoked grant marks the connection `needs_reauth` and stops syncing.
  - Every run is recorded in `gsc_sync_runs`.
- **Opportunities** (`seo_google::insights`, pure and unit-tested) compare
  the last 28 days with the 28 before, using only the property's own data.
  The click-through baseline is the site's own average CTR at each rounded
  position, with at least 5 query/page samples per position.
  - Kinds:
    - `low_ctr`
    - `near_first_page`
    - `declining_page`
    - `emerging_query`
    - `cannibalization`
    - `content_refresh`
    - `device_gap`
  - Every opportunity stores its evidence, its baseline and a `score_basis`:
    estimated additional clicks, clicks lost, or a relative weight.
  - At most 25 of each kind are kept.
  - Opportunities that are no longer detected expire; ones detected again
    reopen; dismissed and done ones keep their status.

## Consequences
- Google calls happen only in the worker, through the SSRF-guarded fetcher.
- Without `SEO_GOOGLE_*` settings, authorize returns 422 with an
  explanation.
- Deleting a connection removes its properties and synchronized data.
  Revoking access at Google is done in the Google account.
- Not done yet:
  - URL Inspection API;
  - seasonal analysis, which needs 13 or more months of data;
  - country-level gaps;
  - matching queries against page titles to find unintended queries;
  - GA4.
- The Indexing API is deliberately not used. Google supports it only for
  job-posting and livestream pages, and nothing can force Google to index a
  page.
- Live verification against Google is pending: there are no OAuth
  credentials in development. All tests use a local, clearly labelled mock
  (`seo_google::mock`, feature `mock`).
