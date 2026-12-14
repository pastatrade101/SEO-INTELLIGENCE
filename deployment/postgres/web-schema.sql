-- The SEO Check web app's own schema "web" in the self-hosted Supabase database, next to the
-- engine's schema "seo". Run once as supabase_admin on database postgres, with the password
-- given on the command line so it never lives in this file:
--   docker exec -i supabase-db psql -U supabase_admin -d postgres -v ON_ERROR_STOP=1 \
--     -v web_password="$SEO_WEB_DB_PASSWORD" < deployment/postgres/web-schema.sql
-- Idempotent. The app's migrations then create its tables in "web" (php artisan migrate).
-- seo_web reaches nothing in schema seo, the engine roles reach nothing in schema web, and
-- Supabase's API roles (anon, authenticated, service_role) are given no access to it.
SELECT 'CREATE ROLE seo_web LOGIN' WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'seo_web') \gexec
ALTER ROLE seo_web WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS PASSWORD :'web_password';
ALTER ROLE seo_web SET search_path = web;
ALTER ROLE seo_web SET idle_in_transaction_session_timeout = '60s';
GRANT CONNECT ON DATABASE postgres TO seo_web;
CREATE SCHEMA IF NOT EXISTS web AUTHORIZATION seo_web;
REVOKE ALL ON SCHEMA web FROM PUBLIC;
