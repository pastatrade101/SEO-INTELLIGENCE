-- Sequential recheck of failed pages, the saved robots.txt text and the
-- separate AI Answer Readiness analysis (phase 1).
--
-- crawl_pages.recheck: one later request for a page that failed during the
--   crawl (server error or network failure), made one at a time after the
--   page phase: {at, status | error, ms, retry_after_s?, gap_ms}. The crawl's
--   own observations, status and error stay unchanged.
-- crawls.robots_txt: the robots.txt body the crawl fetched (at most 512 KiB,
--   the part the parser reads), so other user agents can be evaluated
--   against the same rules. NULL when the file was missing or unavailable,
--   or the crawl ran before this column existed.
-- crawls.answer_readiness: the AI Answer Readiness analysis of the crawl
--   (versioned JSON). It never changes findings or the SEO health score.
--
-- All three columns are nullable and nothing requires them, so older crawls
-- and older application versions keep working.
ALTER TABLE crawl_pages ADD COLUMN recheck jsonb;
ALTER TABLE crawls ADD COLUMN robots_txt text;
ALTER TABLE crawls ADD COLUMN answer_readiness jsonb;
