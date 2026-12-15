# ADR 0006: Crawler, audit engine and monitoring

Status: Accepted (2026-12-11)

## Context
Phase 2 adds outbound HTTP to arbitrary customer websites (crawler, monitors, webhooks). It also adds technical SEO findings, which owners act on. Outbound requests to customer-supplied hosts are the platform's largest SSRF surface. Findings that can't be trusted, or that flood people with noise, would undermine the product.

## Decisions

**One guarded fetcher (`crates/fetch`) for all outbound HTTP.** Crawler, monitors and webhook delivery all use it.
- DNS is resolved by the fetcher's own resolver, and every address is checked against the IP policy. Denied: private, loopback, link-local, CGNAT, multicast, documentation and metadata ranges. IPv6 forms that embed an IPv4 address are judged by that address. The connection is pinned to the checked addresses, so a second DNS answer cannot rebind it.
- Redirects are followed by hand. Each hop is re-checked; loops and more than 10 hops are refused.
- Ports default to 80, 443, 8080 and 8443. Environment proxies are ignored. Bodies are capped after decompression (5 MB by default).
- Private ranges can be allow-listed only by the operator (`SEO_OUTBOUND_ALLOWED_PRIVATE_CIDRS`), for example for an on-premises site.
- Consequence: the worker needs direct DNS and direct outbound connections. It cannot run behind a forward proxy that does DNS itself, because the platform could no longer check the IP it actually connects to.

**Crawl state lives in PostgreSQL.**
- A crawl is a `crawls` row plus its frontier (`crawl_pages`). The runner keeps `concurrency_per_host` pages in flight (default 4) and claims a new URL with `FOR UPDATE SKIP LOCKED` as soon as any page finishes, so a slow page never holds up the others.
- Pause, cancel and resume are flags that the runner reads every second. On pause or cancel, nothing new starts and the pages in flight finish. A worker crash or shutdown leaves URLs in `fetching`; they are re-queued when the crawl job is reclaimed (ADR 0004).
- Politeness: per-host concurrency and delay (request starts at least `min_delay_ms` apart, default 500 ms), raised by robots.txt `crawl-delay` (capped at 30 s), plus a global concurrency limit.
- Status checks of images and external links run 16 at a time. Hosts outside the crawl scope (image CDNs, linked sites) are spaced 100 ms apart, never more than the page delay; the site's own hosts keep the page delay.

**robots.txt follows RFC 9309.** A 4xx means everything is allowed. A 5xx or network failure means nothing is allowed, so the crawl stops with `robots_unavailable` instead of crawling blind. Matching uses the longest rule, with `allow` winning ties.

**Incremental crawling.**
- Conditional GETs use the stored ETag and Last-Modified validators. A 304 reuses the previous snapshot's parsed data.
- A change signature (status, title, meta, canonical, robots, content hash) decides whether a new snapshot is stored.
- History is bounded: only the newest `SEO_CRAWL_HISTORY_KEEP` crawls keep link and resource rows.

**The audit engine (`crates/audit`) is pure and deterministic.**
- It takes a dataset and returns issues, graph metrics (PageRank, click depth) and link opportunities. There is no I/O and no AI, so it is unit-tested on synthetic sites.
- Each rule declares a category, severity, confidence, classification (`error`, `best_practice`, `heuristic` or `experimental`), effort, impact and a plain-language recommendation. See `docs/audit-rules.md`.

**Finding lifecycle is verified by crawls.**
- A finding is resolved only when a crawl covering its page (or the whole site, for site-level rules) no longer detects it. Crawls stopped by budget or emergency stop do not resolve site-level findings.
- A complete crawl that no longer reaches a page at all resolves that page's findings too (event note "URL no longer found"). Without this, findings on URLs that left the site stayed open forever. Pages the crawl reached but skipped (robots, scope) keep their findings.
- A page counts as indexable only when it returns 200, has no `noindex` (meta robots or `X-Robots-Tag`, including `none` and user-agent prefixed forms) and its canonical does not name another URL. The crawler and the audit rules use the same definition.
- A recurrence reopens the same finding and increments `regression_count`. People can ignore or reopen findings, but not resolve them.

**Owner-facing outputs.**
- An action plan groups open findings by rule and ranks them by severity × confidence × log2(1+affected) ÷ effort.
- The website report states what the numbers are based on.
- Per-page reports show the latest snapshot and the open findings for that page.

**Link suggestions.** Deterministic phrase matching (Aho-Corasick) of each target page's H1 or title in other pages' text. Ambiguous phrases are skipped and existing links are never suggested again. There are at most 5 per target and 500 per crawl. They are suggestions only; nothing is written to the website.

**Monitoring and incidents.**
- Monitors (`http`, `ssl`, `dns`, `robots`, `sitemap`, `form`, `submit`) are scheduled by the minute-level `ops.dispatch` job. A failure threshold applies before a monitor counts as down. Targets must be the website's own hosts.
- Incidents are deduplicated by key, with one active incident per key (partial unique index).
- Notifications go out only on creation, escalation, reminders (if the channel asks for them) and recovery, to avoid alert fatigue. Maintenance windows record deliveries as `suppressed`.
- Webhooks are HMAC-SHA256 signed (`X-SEO-Timestamp`, `X-SEO-Signature: v1=...`). Secrets are encrypted with the master key and bound to the channel id as AAD; they are shown once.
- E-mail is sent over SMTP (lettre) only when `SEO_SMTP_URL` is configured. Otherwise e-mail channels are refused, and planned e-mail deliveries are recorded as failed with the reason.

**Form checks and test messages (Client Site Monitor).**
- `form` monitors are passive: once a day the page is loaded and the form (fields, security token, the address it sends to) or a booking widget's script is checked. Nothing is submitted.
- `submit` monitors send one clearly labelled test message through a client's form, at most weekly, and only with the client's written OK, which is stored in the monitor's config (`consent.agreed_by`, `agreed_on`, `how`) and required by the API. The message gives the monitor inbox as the sender's e-mail and carries a reference derived from the job id (`SM-XXXXXXXX`).
- The worker reads the monitor inbox read-only over IMAP (`EXAMINE`, `BODY.PEEK`) and passes when the site's reply e-mail with the reference arrives within `wait_seconds` (default 10 minutes). A retried job finds its own message instead of sending another: the inbox is searched before anything is sent, and a test message is never re-sent on the spot. No CAPTCHA is ever solved or bypassed: when a site asks for one, the test is reported as failed with the site's own reason.
- If the inbox cannot be read, nothing is sent and the result is `degraded` ("Test message not sent"); a sent message whose reply e-mail does not arrive, or a refusal, is `down` at once ("Test message failed"), with a critical incident.
- The inbox is configured with `SEO_MONITOR_INBOX_URL` (`imaps://host:993`), `SEO_MONITOR_INBOX_USER` and `SEO_MONITOR_INBOX_PASSWORD`: all three or none. Without them every test message is reported as not sent.

## Not done (honest limits)
- **JavaScript rendering:** a website with `render_javascript: true` is refused with an explanation. Nothing silently falls back.
- **WhatsApp and push channels:** not implemented.
- **Live verification:** real internet crawling, public DNS, real certificates and a real SMTP server are pending. The tests use local fixtures, a static resolver, rcgen certificates and a static DNS table.
