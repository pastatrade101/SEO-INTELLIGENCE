-- Test messages: a monitor kind that sends one clearly labelled test enquiry
-- through a client's form (only with the client's written OK, recorded in its
-- config) and waits for the site's confirmation e-mail in the monitor inbox.
-- Weekly, so the interval may now be up to 7 days for this kind.
ALTER TABLE monitors DROP CONSTRAINT monitors_kind_check;
ALTER TABLE monitors ADD CONSTRAINT monitors_kind_check
    CHECK (kind IN ('http', 'ssl', 'dns', 'robots', 'sitemap', 'form', 'submit'));
ALTER TABLE monitors DROP CONSTRAINT monitors_interval_seconds_check;
ALTER TABLE monitors ADD CONSTRAINT monitors_interval_seconds_check
    CHECK (interval_seconds BETWEEN 60 AND 86400
           OR (kind = 'submit' AND interval_seconds BETWEEN 60 AND 604800));
