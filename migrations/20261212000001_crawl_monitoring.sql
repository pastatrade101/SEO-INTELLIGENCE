-- Phase 2: crawling, page snapshots, findings, internal links, monitoring,
-- incidents and notifications. Every table is tenant-scoped (RLS at the end).

-- ------------------------------------------------------------------ crawls ----

CREATE TABLE crawls (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    status              text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'paused', 'completed', 'cancelled', 'failed')),
    trigger             text NOT NULL CHECK (trigger IN ('manual', 'scheduled')),
    requested_by        uuid REFERENCES users(id) ON DELETE SET NULL,
    start_url           text NOT NULL,
    -- Snapshot of the crawl settings and scope used for this run.
    config              jsonb NOT NULL,
    pause_requested     boolean NOT NULL DEFAULT false,
    cancel_requested    boolean NOT NULL DEFAULT false,
    -- Why the crawl stopped early, e.g. 'page_budget', 'emergency_stop'.
    stop_reason         text,
    pages_discovered    integer NOT NULL DEFAULT 0,
    pages_crawled       integer NOT NULL DEFAULT 0,
    pages_failed        integer NOT NULL DEFAULT 0,
    pages_not_modified  integer NOT NULL DEFAULT 0,
    pages_changed       integer NOT NULL DEFAULT 0,
    pages_skipped       integer NOT NULL DEFAULT 0,
    -- robots.txt summary, sitemaps, dropped query parameters, error counts.
    stats               jsonb NOT NULL DEFAULT '{}',
    analysis            jsonb,
    error               text,
    started_at          timestamptz,
    finished_at         timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (id, organization_id)
);
CREATE INDEX crawls_website_idx ON crawls (website_id, id DESC);
-- At most one active crawl per website.
CREATE UNIQUE INDEX crawls_one_active ON crawls (website_id) WHERE status IN ('queued', 'running');
CREATE TRIGGER crawls_touch BEFORE UPDATE ON crawls FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- URL registry per website: identity across crawls, validators for
-- conditional requests, pointer to the latest snapshot.
CREATE TABLE pages (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    url                 text NOT NULL,
    url_hash            bytea NOT NULL,
    first_seen_at       timestamptz NOT NULL DEFAULT now(),
    last_seen_at        timestamptz NOT NULL DEFAULT now(),
    last_crawl_id       uuid,
    etag                text,
    last_modified       text,
    latest_snapshot_id  uuid,
    -- Hash of the SEO-relevant fields of the latest snapshot (change detection).
    latest_signature    text,
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, url_hash),
    UNIQUE (id, organization_id)
);

-- A new snapshot is written only when something observable changed
-- (status, content hash, or SEO fields); unchanged fetches point at the
-- previous snapshot. Raw HTML is not stored, only extracted data and text.
CREATE TABLE page_snapshots (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    page_id             uuid NOT NULL,
    crawl_id            uuid NOT NULL,
    fetched_at          timestamptz NOT NULL,
    status_code         integer,
    final_url           text NOT NULL,
    redirect_chain      jsonb NOT NULL DEFAULT '[]',
    content_type        text,
    content_length      integer,
    truncated           boolean NOT NULL DEFAULT false,
    response_ms         integer,
    headers             jsonb NOT NULL DEFAULT '{}',
    title               text,
    meta_description    text,
    h1                  text,
    canonical           text,
    meta_robots         text[] NOT NULL DEFAULT '{}',
    x_robots_tag        text,
    lang                text,
    word_count          integer,
    content_hash        text,
    simhash             bigint,
    -- Headings, hreflang, images, structured data, canonicals, links.
    data                jsonb NOT NULL DEFAULT '{}',
    text_content        text,
    FOREIGN KEY (page_id, organization_id) REFERENCES pages(id, organization_id) ON DELETE CASCADE,
    FOREIGN KEY (crawl_id, organization_id) REFERENCES crawls(id, organization_id) ON DELETE CASCADE,
    UNIQUE (id, organization_id)
);
CREATE INDEX page_snapshots_page_idx ON page_snapshots (page_id, fetched_at DESC);

-- Per-crawl state of every URL: the frontier while running, the record of
-- what was seen afterwards, and link-graph metrics.
CREATE TABLE crawl_pages (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    crawl_id            uuid NOT NULL,
    page_id             uuid NOT NULL,
    url                 text NOT NULL,
    state               text NOT NULL DEFAULT 'queued'
        CHECK (state IN ('queued', 'fetching', 'done', 'failed', 'skipped')),
    skip_reason         text,
    depth               integer NOT NULL,
    priority            smallint NOT NULL DEFAULT 100,
    discovered_from     uuid,
    in_sitemap          boolean NOT NULL DEFAULT false,
    sitemap_lastmod     text,
    status_code         integer,
    snapshot_id         uuid,
    not_modified        boolean NOT NULL DEFAULT false,
    changed             boolean NOT NULL DEFAULT false,
    indexable           boolean,
    error_kind          text,
    error               text,
    attempts            smallint NOT NULL DEFAULT 0,
    fetched_at          timestamptz,
    inlinks             integer,
    outlinks            integer,
    pagerank            double precision,
    FOREIGN KEY (crawl_id, organization_id) REFERENCES crawls(id, organization_id) ON DELETE CASCADE,
    FOREIGN KEY (page_id, organization_id) REFERENCES pages(id, organization_id) ON DELETE CASCADE,
    UNIQUE (crawl_id, page_id)
);
CREATE INDEX crawl_pages_frontier ON crawl_pages (crawl_id, state, priority, depth, id);

CREATE TABLE crawl_links (
    id                  bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    organization_id     uuid NOT NULL,
    crawl_id            uuid NOT NULL,
    from_page_id        uuid NOT NULL,
    to_url              text NOT NULL,
    to_page_id          uuid,
    kind                text NOT NULL CHECK (kind IN ('link', 'image')),
    internal            boolean NOT NULL,
    nofollow            boolean NOT NULL DEFAULT false,
    anchor              text,
    FOREIGN KEY (crawl_id, organization_id) REFERENCES crawls(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX crawl_links_from_idx ON crawl_links (crawl_id, from_page_id);
CREATE INDEX crawl_links_to_idx ON crawl_links (crawl_id, to_page_id);

-- Status checks for images and external links (not crawled, only checked).
CREATE TABLE crawl_resources (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    crawl_id            uuid NOT NULL,
    url                 text NOT NULL,
    url_hash            bytea NOT NULL,
    kind                text NOT NULL CHECK (kind IN ('image', 'external_link')),
    internal            boolean NOT NULL,
    checked             boolean NOT NULL DEFAULT false,
    status_code         integer,
    error_kind          text,
    FOREIGN KEY (crawl_id, organization_id) REFERENCES crawls(id, organization_id) ON DELETE CASCADE,
    UNIQUE (crawl_id, kind, url_hash)
);

-- --------------------------------------------------------------- findings ----

CREATE TABLE findings (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    rule_id             text NOT NULL,
    -- Identity of the occurrence within the rule: usually the URL.
    fingerprint         text NOT NULL,
    page_id             uuid,
    url                 text,
    category            text NOT NULL,
    severity            text NOT NULL CHECK (severity IN ('critical', 'high', 'medium', 'low', 'info')),
    confidence          real NOT NULL CHECK (confidence > 0 AND confidence <= 1),
    classification      text NOT NULL
        CHECK (classification IN ('error', 'best_practice', 'heuristic', 'experimental')),
    title               text NOT NULL,
    evidence            jsonb NOT NULL,
    recommendation      text NOT NULL,
    effort              text NOT NULL CHECK (effort IN ('low', 'medium', 'high')),
    impact              text NOT NULL,
    status              text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'ignored')),
    status_note         text,
    first_seen_at       timestamptz NOT NULL,
    last_seen_at        timestamptz NOT NULL,
    detected_at         timestamptz NOT NULL,
    resolved_at         timestamptz,
    last_crawl_id       uuid,
    regression_count    integer NOT NULL DEFAULT 0,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, rule_id, fingerprint),
    UNIQUE (id, organization_id)
);
CREATE INDEX findings_website_status_idx ON findings (website_id, status, severity, id);
CREATE TRIGGER findings_touch BEFORE UPDATE ON findings FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE finding_events (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    finding_id          uuid NOT NULL,
    kind                text NOT NULL CHECK (kind IN ('opened', 'resolved', 'regressed', 'ignored', 'reopened')),
    crawl_id            uuid,
    actor_user_id       uuid REFERENCES users(id) ON DELETE SET NULL,
    note                text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (finding_id, organization_id) REFERENCES findings(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX finding_events_finding_idx ON finding_events (finding_id, created_at);

CREATE TABLE link_opportunities (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    crawl_id            uuid NOT NULL,
    source_page_id      uuid NOT NULL,
    target_page_id      uuid NOT NULL,
    source_url          text NOT NULL,
    target_url          text NOT NULL,
    anchor_text         text NOT NULL,
    context             text NOT NULL,
    score               real NOT NULL,
    reason              jsonb NOT NULL,
    status              text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'accepted', 'dismissed')),
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, source_page_id, target_page_id)
);
CREATE INDEX link_opportunities_website_idx ON link_opportunities (website_id, status, score DESC);
CREATE TRIGGER link_opportunities_touch BEFORE UPDATE ON link_opportunities FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- ------------------------------------------------------------- monitoring ----

CREATE TABLE monitors (
    id                    uuid PRIMARY KEY,
    organization_id       uuid NOT NULL,
    website_id            uuid NOT NULL,
    kind                  text NOT NULL CHECK (kind IN ('http', 'ssl', 'dns', 'robots', 'sitemap')),
    name                  text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    -- URL for http/robots/sitemap, hostname for ssl/dns.
    target                text NOT NULL,
    config                jsonb NOT NULL DEFAULT '{}',
    interval_seconds      integer NOT NULL CHECK (interval_seconds BETWEEN 60 AND 86400),
    failure_threshold     integer NOT NULL DEFAULT 2 CHECK (failure_threshold BETWEEN 1 AND 10),
    enabled               boolean NOT NULL DEFAULT true,
    state                 text NOT NULL DEFAULT 'unknown' CHECK (state IN ('unknown', 'up', 'degraded', 'down')),
    consecutive_failures  integer NOT NULL DEFAULT 0,
    -- Hash of the last observed content (DNS answers, robots.txt) for change detection.
    last_fingerprint      text,
    last_checked_at       timestamptz,
    last_state_change_at  timestamptz,
    next_check_at         timestamptz NOT NULL DEFAULT now(),
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, kind, target),
    UNIQUE (id, organization_id)
);
CREATE INDEX monitors_due_idx ON monitors (next_check_at) WHERE enabled;
CREATE TRIGGER monitors_touch BEFORE UPDATE ON monitors FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE monitor_checks (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    monitor_id          uuid NOT NULL,
    checked_at          timestamptz NOT NULL DEFAULT now(),
    outcome             text NOT NULL CHECK (outcome IN ('up', 'degraded', 'down')),
    latency_ms          integer,
    status_code         integer,
    error               text,
    details             jsonb NOT NULL DEFAULT '{}',
    FOREIGN KEY (monitor_id, organization_id) REFERENCES monitors(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX monitor_checks_monitor_idx ON monitor_checks (monitor_id, checked_at DESC);

-- -------------------------------------------------------------- incidents ----

CREATE TABLE incidents (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid,
    -- Grouping key: events with the same key join the open incident.
    dedup_key           text NOT NULL,
    source              text NOT NULL CHECK (source IN ('monitor', 'crawl')),
    title               text NOT NULL,
    severity            text NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
    status              text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'acknowledged', 'resolved')),
    opened_at           timestamptz NOT NULL DEFAULT now(),
    acknowledged_at     timestamptz,
    acknowledged_by     uuid REFERENCES users(id) ON DELETE SET NULL,
    resolved_at         timestamptz,
    resolved_by         uuid REFERENCES users(id) ON DELETE SET NULL,
    resolution          text,
    last_event_at       timestamptz NOT NULL DEFAULT now(),
    event_count         integer NOT NULL DEFAULT 1,
    reminded_at         timestamptz,
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (id, organization_id)
);
CREATE UNIQUE INDEX incidents_active_key ON incidents (organization_id, dedup_key) WHERE status <> 'resolved';
CREATE INDEX incidents_org_idx ON incidents (organization_id, status, id DESC);

CREATE TABLE incident_events (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    incident_id         uuid NOT NULL,
    kind                text NOT NULL,
    message             text NOT NULL,
    details             jsonb NOT NULL DEFAULT '{}',
    created_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (incident_id, organization_id) REFERENCES incidents(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX incident_events_incident_idx ON incident_events (incident_id, created_at);

CREATE TABLE notification_channels (
    id                    uuid PRIMARY KEY,
    organization_id       uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name                  text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    kind                  text NOT NULL CHECK (kind IN ('email', 'webhook')),
    -- email: {"recipients": [...]}; webhook: {"url": "..."}.
    config                jsonb NOT NULL,
    -- Webhook signing secret, encrypted with the master key (AAD = channel id).
    secret_ciphertext     bytea,
    encryption_key_id     text,
    min_severity          text NOT NULL DEFAULT 'warning' CHECK (min_severity IN ('info', 'warning', 'critical')),
    -- Re-notify about unacknowledged critical incidents after this many minutes.
    remind_after_minutes  integer CHECK (remind_after_minutes BETWEEN 5 AND 10080),
    enabled               boolean NOT NULL DEFAULT true,
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, organization_id)
);
CREATE TRIGGER notification_channels_touch BEFORE UPDATE ON notification_channels FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE notifications (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    incident_id         uuid NOT NULL,
    -- NULL: the website's own notification_preferences.emails.
    channel_id          uuid,
    channel_kind        text NOT NULL CHECK (channel_kind IN ('email', 'webhook')),
    event               text NOT NULL CHECK (event IN ('opened', 'escalated', 'reminder', 'resolved')),
    status              text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed', 'suppressed')),
    suppressed_reason   text,
    recipients          text[] NOT NULL DEFAULT '{}',
    attempts            integer NOT NULL DEFAULT 0,
    last_error          text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    sent_at             timestamptz,
    FOREIGN KEY (incident_id, organization_id) REFERENCES incidents(id, organization_id) ON DELETE CASCADE,
    FOREIGN KEY (channel_id, organization_id) REFERENCES notification_channels(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX notifications_incident_idx ON notifications (incident_id, created_at);

CREATE TABLE maintenance_windows (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    -- NULL: applies to every website of the organization.
    website_id          uuid,
    starts_at           timestamptz NOT NULL,
    ends_at             timestamptz NOT NULL,
    reason              text NOT NULL CHECK (char_length(reason) BETWEEN 1 AND 500),
    created_by          uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    CHECK (ends_at > starts_at),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX maintenance_windows_org_idx ON maintenance_windows (organization_id, ends_at);

-- ------------------------------------------------------------------ RLS ----

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY[
        'crawls', 'pages', 'page_snapshots', 'crawl_pages', 'crawl_links', 'crawl_resources',
        'findings', 'finding_events', 'link_opportunities',
        'monitors', 'monitor_checks',
        'incidents', 'incident_events', 'notification_channels', 'notifications', 'maintenance_windows'
    ] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (organization_id = app_current_org()) '
                       'WITH CHECK (organization_id = app_current_org())', t);
    END LOOP;
END $$;

-- -------------------------------------------------------- system schedules ----

INSERT INTO schedules (id, organization_id, name, kind, interval_seconds) VALUES
    ('00000000-0000-7000-8000-0000000000a4', NULL, 'dispatch due monitors, crawls and reminders', 'ops.dispatch', 60),
    ('00000000-0000-7000-8000-0000000000a5', NULL, 'prune old crawl and monitoring data', 'maintenance.prune_history', 86400);
