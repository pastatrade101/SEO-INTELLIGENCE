-- Evidence and verification for production-quality reports.
--
-- crawl_pages.sitemap_url: the sitemap file that listed the URL (first one
--   seen), so a sitemap finding can name the file to edit.
-- crawl_pages.observations: every request made for the URL in this crawl
--   (time, status or error class, response time, a request id header when the
--   server sent one). A 5xx answer is retried with backoff, so this shows
--   whether an error was seen once, reproduced, or recovered on retry.
-- findings.times_seen: number of consecutive crawls that reported the
--   finding. A finding is called persistent only when seen in 2+ crawls.
ALTER TABLE crawl_pages ADD COLUMN sitemap_url text;
ALTER TABLE crawl_pages ADD COLUMN observations jsonb;
ALTER TABLE findings ADD COLUMN times_seen integer NOT NULL DEFAULT 1;
