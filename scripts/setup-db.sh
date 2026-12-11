#!/usr/bin/env bash
# Create roles and a platform database on an existing PostgreSQL cluster.
# Usage:
#   ADMIN_URL=postgres://postgres@localhost/postgres \
#   DB_NAME=seo OWNER_PASSWORD=... APP_PASSWORD=... WORKER_PASSWORD=... \
#   ./scripts/setup-db.sh
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
: "${ADMIN_URL:?set ADMIN_URL to a superuser connection URL}"
: "${DB_NAME:=seo}"
: "${OWNER_PASSWORD:?}" "${APP_PASSWORD:?}" "${WORKER_PASSWORD:?}"

psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -q -f "$here/deployment/postgres/roles.sql"
psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -q \
  -v owner_pw="$OWNER_PASSWORD" -v app_pw="$APP_PASSWORD" -v worker_pw="$WORKER_PASSWORD" <<'SQL'
ALTER ROLE seo_owner PASSWORD :'owner_pw';
ALTER ROLE seo_app PASSWORD :'app_pw';
ALTER ROLE seo_worker PASSWORD :'worker_pw';
SQL

if ! psql "$ADMIN_URL" -tAc "SELECT 1 FROM pg_database WHERE datname = '$DB_NAME'" | grep -q 1; then
  psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -q -c "CREATE DATABASE \"$DB_NAME\" OWNER seo_owner"
fi
db_url="$(echo "$ADMIN_URL" | sed -E "s#/[^/?]+(\?|$)#/$DB_NAME\1#")"
psql "$db_url" -v ON_ERROR_STOP=1 -q -f "$here/deployment/postgres/database-grants.sql"
echo "database $DB_NAME ready; now run: seo-cli migrate (with SEO_DATABASE_URL for seo_owner)"
