-- Response time of every fresh fetch in a crawl. page_snapshots.response_ms is
-- written only when a page changed, so a re-crawl of an unchanged site had no
-- timing samples at all. NULL for 304 answers (not re-measured), failures and
-- skipped URLs.
ALTER TABLE crawl_pages ADD COLUMN response_ms integer;
