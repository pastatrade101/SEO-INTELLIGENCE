-- Phase 3 (part 1): Google connections (OAuth), Search Console properties,
-- synchronized metrics and search opportunities.

-- ------------------------------------------------------- google connections ----

-- One authorized Google account per row. The refresh token is encrypted with
-- the master key (AAD = connection id); access tokens are never stored.
CREATE TABLE google_connections (
    id                      uuid PRIMARY KEY,
    organization_id         uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    label                   text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 200),
    -- pending: code received, exchange not done yet; active; needs_reauth:
    -- Google rejected the refresh token (revoked or expired); failed: the
    -- code exchange failed.
    status                  text NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'active', 'needs_reauth', 'failed')),
    scopes                  text[] NOT NULL DEFAULT '{}',
    -- Authorization code awaiting exchange (encrypted, AAD = id); cleared
    -- once exchanged. Codes expire within minutes at Google.
    code_ciphertext         bytea,
    verifier_ciphertext     bytea,
    refresh_token_ciphertext bytea,
    encryption_key_id       text,
    -- Search Console properties this account can read (from sites.list).
    available_sites         jsonb NOT NULL DEFAULT '[]',
    sites_refreshed_at      timestamptz,
    last_error              text,
    created_by              uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at              timestamptz NOT NULL DEFAULT now(),
    updated_at              timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, organization_id)
);
CREATE INDEX google_connections_org_idx ON google_connections (organization_id);
CREATE TRIGGER google_connections_touch BEFORE UPDATE ON google_connections FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- OAuth authorization requests in flight. Looked up by the SHA-256 of the
-- random `state` parameter when Google redirects the browser back (no
-- session is available then), so this table is keyed globally and has no
-- RLS policy, like agent_credentials. Rows are single-use and expire after
-- 10 minutes; they hold no customer data.
CREATE TABLE google_oauth_states (
    state_hash              bytea PRIMARY KEY,
    organization_id         uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    user_id                 uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    label                   text NOT NULL,
    -- PKCE code verifier, encrypted (AAD = state hash).
    verifier_ciphertext     bytea NOT NULL,
    encryption_key_id       text NOT NULL,
    expires_at              timestamptz NOT NULL,
    created_at              timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX google_oauth_states_expiry_idx ON google_oauth_states (expires_at);

-- -------------------------------------------------- search console property ----

CREATE TABLE gsc_properties (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    connection_id       uuid NOT NULL,
    -- As Search Console names it: `sc-domain:example.com` or a URL prefix.
    site_url            text NOT NULL,
    sync_enabled        boolean NOT NULL DEFAULT true,
    -- Days of history fetched on the first sync (Search Console keeps ~16 months).
    history_days        integer NOT NULL DEFAULT 90 CHECK (history_days BETWEEN 7 AND 480),
    -- Last date (inclusive) for which data has been stored.
    synced_through      date,
    last_sync_at        timestamptz,
    last_sync_status    text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    FOREIGN KEY (connection_id, organization_id) REFERENCES google_connections(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id),
    UNIQUE (id, organization_id)
);
CREATE TRIGGER gsc_properties_touch BEFORE UPDATE ON gsc_properties FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE gsc_sync_runs (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    status              text NOT NULL DEFAULT 'running'
        CHECK (status IN ('running', 'succeeded', 'failed')),
    date_from           date,
    date_to             date,
    rows_stored         bigint NOT NULL DEFAULT 0,
    api_calls           integer NOT NULL DEFAULT 0,
    error               text,
    started_at          timestamptz NOT NULL DEFAULT now(),
    finished_at         timestamptz,
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX gsc_sync_runs_property_idx ON gsc_sync_runs (property_id, started_at DESC);

-- ------------------------------------------------------------------ metrics ----
-- Search Console reports position as an impression-weighted average; we
-- store `position_sum` = position × impressions so periods can be
-- re-aggregated exactly (sum(position_sum) / sum(impressions)).

-- Whole-property totals per day (include anonymized queries).
CREATE TABLE gsc_daily (
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    date                date NOT NULL,
    clicks              bigint NOT NULL,
    impressions         bigint NOT NULL,
    position_sum        double precision NOT NULL,
    PRIMARY KEY (property_id, date),
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);

-- Per page per day.
CREATE TABLE gsc_page_daily (
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    date                date NOT NULL,
    page                text NOT NULL,
    clicks              bigint NOT NULL,
    impressions         bigint NOT NULL,
    position_sum        double precision NOT NULL,
    PRIMARY KEY (property_id, date, page),
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);

-- Per page and query per day (anonymized queries are not included by Google).
CREATE TABLE gsc_query_daily (
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    date                date NOT NULL,
    page                text NOT NULL,
    query               text NOT NULL,
    clicks              bigint NOT NULL,
    impressions         bigint NOT NULL,
    position_sum        double precision NOT NULL,
    PRIMARY KEY (property_id, date, page, query),
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX gsc_query_daily_query_idx ON gsc_query_daily (property_id, query, date);

-- Per day for one other dimension: country (ISO 3166-1 alpha-3, as Google
-- returns it), device or searchAppearance.
CREATE TABLE gsc_dimension_daily (
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    date                date NOT NULL,
    dimension           text NOT NULL CHECK (dimension IN ('country', 'device', 'searchAppearance')),
    key                 text NOT NULL,
    clicks              bigint NOT NULL,
    impressions         bigint NOT NULL,
    position_sum        double precision NOT NULL,
    PRIMARY KEY (property_id, date, dimension, key),
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);

CREATE TABLE gsc_sitemaps (
    organization_id     uuid NOT NULL,
    property_id         uuid NOT NULL,
    path                text NOT NULL,
    last_submitted      timestamptz,
    last_downloaded     timestamptz,
    is_pending          boolean,
    is_sitemaps_index   boolean,
    warnings            bigint,
    errors              bigint,
    contents            jsonb NOT NULL DEFAULT '[]',
    fetched_at          timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (property_id, path),
    FOREIGN KEY (property_id, organization_id) REFERENCES gsc_properties(id, organization_id) ON DELETE CASCADE
);

-- ------------------------------------------------------ search opportunities ----

CREATE TABLE search_opportunities (
    id                  uuid PRIMARY KEY,
    organization_id     uuid NOT NULL,
    website_id          uuid NOT NULL,
    kind                text NOT NULL,
    -- Identity within the kind (page, query or page+query).
    fingerprint         text NOT NULL,
    page                text,
    query               text,
    title               text NOT NULL,
    recommendation      text NOT NULL,
    -- Observed numbers behind the suggestion, including the comparison
    -- baseline used (always derived from this property's own data).
    evidence            jsonb NOT NULL,
    -- Ranking within the website: estimated additional clicks where a
    -- formula is defined (see docs), otherwise a relative weight.
    score               double precision NOT NULL,
    period_start        date NOT NULL,
    period_end          date NOT NULL,
    status              text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'dismissed', 'done', 'expired')),
    first_detected_at   timestamptz NOT NULL DEFAULT now(),
    last_detected_at    timestamptz NOT NULL DEFAULT now(),
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, kind, fingerprint)
);
CREATE INDEX search_opportunities_website_idx ON search_opportunities (website_id, status, score DESC);
CREATE TRIGGER search_opportunities_touch BEFORE UPDATE ON search_opportunities FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- ---------------------------------------------------------------------- RLS ----

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY[
        'google_connections', 'gsc_properties', 'gsc_sync_runs', 'gsc_daily', 'gsc_page_daily',
        'gsc_query_daily', 'gsc_dimension_daily', 'gsc_sitemaps', 'search_opportunities'
    ] LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (organization_id = app_current_org()) '
                       'WITH CHECK (organization_id = app_current_org())', t);
    END LOOP;
END $$;
