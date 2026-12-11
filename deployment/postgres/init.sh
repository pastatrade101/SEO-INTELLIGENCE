#!/usr/bin/env bash
# Runs once, inside the official postgres image, on first start of an empty
# data volume (/docker-entrypoint-initdb.d). Creates the three roles and the
# platform database with the same grants as scripts/setup-db.sh.
set -euo pipefail
: "${SEO_DB_NAME:=seo}"
: "${SEO_OWNER_PASSWORD:?}" "${SEO_APP_PASSWORD:?}" "${SEO_WORKER_PASSWORD:?}"

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres -q -f /seo-sql/roles.sql
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres -q \
  -v owner_pw="$SEO_OWNER_PASSWORD" -v app_pw="$SEO_APP_PASSWORD" -v worker_pw="$SEO_WORKER_PASSWORD" <<'SQL'
ALTER ROLE seo_owner PASSWORD :'owner_pw';
ALTER ROLE seo_app PASSWORD :'app_pw';
ALTER ROLE seo_worker PASSWORD :'worker_pw';
SQL
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres -q -c "CREATE DATABASE \"$SEO_DB_NAME\" OWNER seo_owner"
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$SEO_DB_NAME" -q -f /seo-sql/database-grants.sql
