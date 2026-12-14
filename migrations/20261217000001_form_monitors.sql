-- Passive form checks: a monitor kind that loads a page and checks that its
-- form (fields, the address it sends to, the security token) or a booking
-- widget's script is still there. Nothing is submitted.
ALTER TABLE monitors DROP CONSTRAINT monitors_kind_check;
ALTER TABLE monitors ADD CONSTRAINT monitors_kind_check
    CHECK (kind IN ('http', 'ssl', 'dns', 'robots', 'sitemap', 'form'));
