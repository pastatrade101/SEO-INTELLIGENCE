-- Phase 1 foundation schema.
-- Tenant-scoped tables carry organization_id and are protected by row-level
-- security (ADR 0003). Composite foreign keys (id, organization_id) guarantee a
-- child row can never point at a parent that belongs to another organization.

CREATE EXTENSION IF NOT EXISTS citext;

CREATE FUNCTION app_current_org() RETURNS uuid
LANGUAGE sql STABLE AS $$
    SELECT nullif(current_setting('app.org_id', true), '')::uuid
$$;

CREATE FUNCTION touch_updated_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at := now();
    RETURN NEW;
END;
$$;

-- ---------------------------------------------------------------- global ----

CREATE TABLE system_settings (
    key         text PRIMARY KEY,
    value       jsonb NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);
INSERT INTO system_settings (key, value) VALUES ('emergency_stop', 'false'::jsonb);

CREATE TABLE organizations (
    id                       uuid PRIMARY KEY,
    name                     text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    slug                     text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,62}$'),
    shared_learning_enabled  boolean NOT NULL DEFAULT false,
    emergency_stop           boolean NOT NULL DEFAULT false,
    created_at               timestamptz NOT NULL DEFAULT now(),
    updated_at               timestamptz NOT NULL DEFAULT now()
);
CREATE TRIGGER organizations_touch BEFORE UPDATE ON organizations
    FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE users (
    id                 uuid PRIMARY KEY,
    email              citext NOT NULL UNIQUE CHECK (char_length(email) BETWEEN 3 AND 320),
    display_name       text NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 200),
    password_hash      text NOT NULL,
    is_platform_admin  boolean NOT NULL DEFAULT false,
    disabled_at        timestamptz,
    last_login_at      timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now()
);
CREATE TRIGGER users_touch BEFORE UPDATE ON users
    FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE user_sessions (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash    bytea NOT NULL UNIQUE,
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_used_at  timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz NOT NULL,
    revoked_at    timestamptz
);
CREATE INDEX user_sessions_user_idx ON user_sessions (user_id);
CREATE INDEX user_sessions_expiry_idx ON user_sessions (expires_at);

CREATE TABLE roles (
    id           uuid PRIMARY KEY,
    key          text NOT NULL UNIQUE,
    name         text NOT NULL,
    description  text NOT NULL DEFAULT '',
    rank         int  NOT NULL  -- higher = more privileged; used to stop escalation
);

CREATE TABLE role_permissions (
    role_id     uuid NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    permission  text NOT NULL,
    PRIMARY KEY (role_id, permission)
);

INSERT INTO roles (id, key, name, description, rank) VALUES
    ('00000000-0000-7000-8000-000000000001', 'owner',  'Owner',  'Full control of the organization, including members and roles', 400),
    ('00000000-0000-7000-8000-000000000002', 'admin',  'Admin',  'Manage projects, websites, agents and members (except owners)', 300),
    ('00000000-0000-7000-8000-000000000003', 'editor', 'Editor', 'Manage projects and websites', 200),
    ('00000000-0000-7000-8000-000000000004', 'viewer', 'Viewer', 'Read-only access', 100);

INSERT INTO role_permissions (role_id, permission)
SELECT r.id, p.permission
FROM roles r
JOIN (VALUES
    ('owner','org.read'), ('owner','org.manage'), ('owner','members.read'), ('owner','members.manage'),
    ('owner','projects.read'), ('owner','projects.manage'), ('owner','agents.read'), ('owner','agents.manage'),
    ('owner','jobs.read'), ('owner','jobs.manage'), ('owner','audit.read'),
    ('admin','org.read'), ('admin','members.read'), ('admin','members.manage'),
    ('admin','projects.read'), ('admin','projects.manage'), ('admin','agents.read'), ('admin','agents.manage'),
    ('admin','jobs.read'), ('admin','jobs.manage'), ('admin','audit.read'),
    ('editor','org.read'), ('editor','members.read'), ('editor','projects.read'), ('editor','projects.manage'),
    ('editor','agents.read'), ('editor','jobs.read'),
    ('viewer','org.read'), ('viewer','projects.read'), ('viewer','agents.read'), ('viewer','jobs.read')
) AS p(role_key, permission) ON p.role_key = r.key;

CREATE TABLE memberships (
    user_id          uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    organization_id  uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    role_id          uuid NOT NULL REFERENCES roles(id),
    created_at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, organization_id)
);
CREATE INDEX memberships_org_idx ON memberships (organization_id);

-- ------------------------------------------------------ tenant hierarchy ----

CREATE TABLE workspaces (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    UNIQUE (organization_id, name),
    UNIQUE (id, organization_id)
);

CREATE TABLE clients (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL,
    workspace_id     uuid NOT NULL,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id, organization_id) REFERENCES workspaces(id, organization_id) ON DELETE CASCADE,
    UNIQUE (workspace_id, name),
    UNIQUE (id, organization_id)
);

CREATE TABLE projects (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL,
    workspace_id     uuid NOT NULL,
    client_id        uuid,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    description      text NOT NULL DEFAULT '' CHECK (char_length(description) <= 4000),
    emergency_stop   boolean NOT NULL DEFAULT false,
    archived_at      timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (workspace_id, organization_id) REFERENCES workspaces(id, organization_id) ON DELETE CASCADE,
    FOREIGN KEY (client_id, organization_id) REFERENCES clients(id, organization_id) ON DELETE SET NULL (client_id),
    UNIQUE (workspace_id, name),
    UNIQUE (id, organization_id)
);
CREATE INDEX projects_org_idx ON projects (organization_id, id);

CREATE TABLE websites (
    id                        uuid PRIMARY KEY,
    organization_id           uuid NOT NULL,
    project_id                uuid NOT NULL,
    name                      text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    primary_domain            text NOT NULL,
    industry                  text NOT NULL DEFAULT 'other',
    target_countries          text[] NOT NULL DEFAULT '{}',
    target_languages          text[] NOT NULL DEFAULT '{}',
    business_objectives       jsonb NOT NULL DEFAULT '[]',
    target_audiences          jsonb NOT NULL DEFAULT '[]',
    conversion_objectives     jsonb NOT NULL DEFAULT '[]',
    crawl_config              jsonb NOT NULL DEFAULT '{}',
    notification_preferences  jsonb NOT NULL DEFAULT '{}',
    -- Section 18: every new website starts monitor-only.
    optimization_level        text NOT NULL DEFAULT 'monitor'
        CHECK (optimization_level IN ('monitor', 'recommend', 'approval_required', 'autopilot')),
    archived_at               timestamptz,
    created_at                timestamptz NOT NULL DEFAULT now(),
    updated_at                timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (project_id, organization_id) REFERENCES projects(id, organization_id) ON DELETE CASCADE,
    UNIQUE (organization_id, primary_domain),
    UNIQUE (id, organization_id)
);
CREATE INDEX websites_project_idx ON websites (project_id, id);
CREATE INDEX websites_org_idx ON websites (organization_id, id);

CREATE TABLE website_domains (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL,
    website_id       uuid NOT NULL,
    hostname         text NOT NULL,
    kind             text NOT NULL CHECK (kind IN ('primary', 'alias', 'redirect')),
    created_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, hostname)
);

CREATE TABLE environments (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL,
    website_id       uuid NOT NULL,
    name             text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    kind             text NOT NULL CHECK (kind IN ('production', 'staging', 'development')),
    base_url         text NOT NULL CHECK (base_url ~ '^https?://'),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (website_id, name)
);

CREATE TRIGGER workspaces_touch BEFORE UPDATE ON workspaces FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
CREATE TRIGGER clients_touch BEFORE UPDATE ON clients FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
CREATE TRIGGER projects_touch BEFORE UPDATE ON projects FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
CREATE TRIGGER websites_touch BEFORE UPDATE ON websites FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
CREATE TRIGGER environments_touch BEFORE UPDATE ON environments FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

-- ------------------------------------------------------------------ agents ----

CREATE TABLE agents (
    id                uuid PRIMARY KEY,
    organization_id   uuid NOT NULL,
    website_id        uuid NOT NULL,
    name              text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 200),
    agent_version     text NOT NULL CHECK (char_length(agent_version) <= 64),
    runtime           text NOT NULL DEFAULT '' CHECK (char_length(runtime) <= 64),
    protocol_version  text NOT NULL,
    status            text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    health            text NOT NULL DEFAULT 'unknown' CHECK (health IN ('unknown', 'ok', 'degraded')),
    last_seen_at      timestamptz,
    last_heartbeat    jsonb,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE,
    UNIQUE (id, organization_id)
);
CREATE INDEX agents_org_idx ON agents (organization_id, id);
CREATE TRIGGER agents_touch BEFORE UPDATE ON agents FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE agent_capabilities (
    agent_id         uuid NOT NULL,
    organization_id  uuid NOT NULL,
    name             text NOT NULL CHECK (name ~ '^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*){1,5}$'),
    version          text NOT NULL CHECK (char_length(version) <= 32),
    risk             text NOT NULL CHECK (risk IN ('read', 'low', 'high')),
    declared_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (agent_id, name),
    FOREIGN KEY (agent_id, organization_id) REFERENCES agents(id, organization_id) ON DELETE CASCADE
);

-- Looked up by secret hash before the organization is known: no RLS (ADR 0003).
CREATE TABLE agent_enrollment_tokens (
    id               uuid PRIMARY KEY,
    organization_id  uuid NOT NULL,
    website_id       uuid NOT NULL,
    name             text NOT NULL,
    token_hash       bytea NOT NULL UNIQUE,
    expires_at       timestamptz NOT NULL,
    used_at          timestamptz,
    created_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (website_id, organization_id) REFERENCES websites(id, organization_id) ON DELETE CASCADE
);

CREATE TABLE agent_credentials (
    id                 uuid PRIMARY KEY,
    key_id             text NOT NULL UNIQUE,
    agent_id           uuid NOT NULL,
    organization_id    uuid NOT NULL,
    secret_ciphertext  bytea NOT NULL,
    encryption_key_id  text NOT NULL,
    created_at         timestamptz NOT NULL DEFAULT now(),
    expires_at         timestamptz,
    revoked_at         timestamptz,
    FOREIGN KEY (agent_id, organization_id) REFERENCES agents(id, organization_id) ON DELETE CASCADE
);
CREATE INDEX agent_credentials_agent_idx ON agent_credentials (agent_id);

CREATE TABLE agent_nonces (
    key_id   text NOT NULL,
    nonce    text NOT NULL,
    seen_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (key_id, nonce)
);
CREATE INDEX agent_nonces_seen_idx ON agent_nonces (seen_at);

-- -------------------------------------------------------------------- jobs ----

CREATE TABLE jobs (
    id                uuid PRIMARY KEY,
    organization_id   uuid REFERENCES organizations(id) ON DELETE CASCADE, -- NULL = system job
    kind              text NOT NULL CHECK (kind ~ '^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$'),
    payload           jsonb NOT NULL DEFAULT '{}',
    status            text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'succeeded', 'failed', 'dead', 'cancelled')),
    priority          smallint NOT NULL DEFAULT 100,   -- lower runs first
    run_at            timestamptz NOT NULL DEFAULT now(),
    attempts          int NOT NULL DEFAULT 0,
    max_attempts      int NOT NULL DEFAULT 5 CHECK (max_attempts BETWEEN 1 AND 100),
    idempotency_key   text CHECK (char_length(idempotency_key) <= 200),
    lease_owner       text,
    lease_expires_at  timestamptz,
    cancel_requested  boolean NOT NULL DEFAULT false,
    last_error        text,
    result            jsonb,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    finished_at       timestamptz
);
CREATE UNIQUE INDEX jobs_idempotency_uq ON jobs
    (coalesce(organization_id, '00000000-0000-0000-0000-000000000000'::uuid), kind, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE INDEX jobs_ready_idx ON jobs (priority, run_at) WHERE status = 'queued';
CREATE INDEX jobs_lease_idx ON jobs (lease_expires_at) WHERE status = 'running';
CREATE INDEX jobs_org_idx ON jobs (organization_id, id);
CREATE TRIGGER jobs_touch BEFORE UPDATE ON jobs FOR EACH ROW EXECUTE FUNCTION touch_updated_at();

CREATE TABLE job_attempts (
    id               uuid PRIMARY KEY,
    job_id           uuid NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    organization_id  uuid,
    attempt          int NOT NULL,
    worker_id        text NOT NULL,
    started_at       timestamptz NOT NULL DEFAULT now(),
    finished_at      timestamptz,
    outcome          text CHECK (outcome IN ('succeeded', 'failed', 'lease_lost', 'cancelled')),
    error            text,
    UNIQUE (job_id, attempt)
);

CREATE TABLE schedules (
    id                uuid PRIMARY KEY,
    organization_id   uuid REFERENCES organizations(id) ON DELETE CASCADE, -- NULL = system schedule
    name              text NOT NULL,
    kind              text NOT NULL,
    payload           jsonb NOT NULL DEFAULT '{}',
    interval_seconds  int NOT NULL CHECK (interval_seconds >= 60),
    next_run_at       timestamptz NOT NULL DEFAULT now(),
    enabled           boolean NOT NULL DEFAULT true,
    last_enqueued_at  timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (organization_id, name)
);
CREATE INDEX schedules_due_idx ON schedules (next_run_at) WHERE enabled;

INSERT INTO schedules (id, organization_id, name, kind, interval_seconds) VALUES
    ('00000000-0000-7000-8000-0000000000a1', NULL, 'prune agent nonces', 'maintenance.prune_agent_nonces', 300),
    ('00000000-0000-7000-8000-0000000000a2', NULL, 'prune expired sessions', 'maintenance.prune_sessions', 3600),
    ('00000000-0000-7000-8000-0000000000a3', NULL, 'prune finished jobs', 'maintenance.prune_jobs', 86400);

-- ----------------------------------------------------------------- audit ----

CREATE TABLE audit_logs (
    id               uuid PRIMARY KEY,
    organization_id  uuid REFERENCES organizations(id) ON DELETE CASCADE,
    actor_type       text NOT NULL CHECK (actor_type IN ('user', 'agent', 'system')),
    actor_id         uuid,
    action           text NOT NULL,
    target_type      text,
    target_id        uuid,
    metadata         jsonb NOT NULL DEFAULT '{}',
    request_id       text,
    created_at       timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_logs_org_idx ON audit_logs (organization_id, id DESC);

-- ------------------------------------------------------ row-level security ----

DO $$
DECLARE t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['workspaces','clients','projects','websites','website_domains',
                             'environments','agents','agent_capabilities','jobs','job_attempts','schedules']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (organization_id = app_current_org()) '
                       'WITH CHECK (organization_id = app_current_org())', t);
    END LOOP;
END $$;

ALTER TABLE audit_logs ENABLE ROW LEVEL SECURITY;
CREATE POLICY audit_read ON audit_logs FOR SELECT USING (organization_id = app_current_org());
CREATE POLICY audit_insert ON audit_logs FOR INSERT
    WITH CHECK (organization_id IS NULL OR organization_id = app_current_org());

-- The audit log is append-only for every role, including the owner.
CREATE FUNCTION audit_logs_append_only() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'audit_logs is append-only' USING ERRCODE = 'insufficient_privilege';
END;
$$;
CREATE TRIGGER audit_logs_no_update BEFORE UPDATE OR DELETE ON audit_logs
    FOR EACH ROW EXECUTE FUNCTION audit_logs_append_only();
CREATE TRIGGER audit_logs_no_truncate BEFORE TRUNCATE ON audit_logs
    FOR EACH STATEMENT EXECUTE FUNCTION audit_logs_append_only();
