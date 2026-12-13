#!/bin/sh
# Starts the SEO Check web app: storage folders, the SQLite database and its migrations,
# Laravel's caches (config, routes, views), the hourly cleanup, then FrankenPHP. Runs as www-data.
set -e
cd /app

mkdir -p storage/framework/cache/data storage/framework/sessions storage/framework/views storage/logs
if [ -n "$DB_DATABASE" ] && [ ! -f "$DB_DATABASE" ]; then
  touch "$DB_DATABASE"
fi

php artisan migrate --force --no-interaction
php artisan optimize

# Delete checks past SEO_KEEP_HOURS (default 24), with the engine data for
# their sites, at start and then hourly. A sleeping shell costs almost nothing;
# PHP runs only for the seconds the cleanup takes. Output has counts only.
(
  while :; do
    php artisan seo:prune --no-interaction || true
    sleep 3600
  done
) &

exec frankenphp run --config /etc/frankenphp/seo.Caddyfile
