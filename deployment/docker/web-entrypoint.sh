#!/bin/sh
# Starts the SEO Check web app: storage folders, the SQLite database and its migrations,
# Laravel's caches (config, routes, views), then FrankenPHP. Runs as www-data.
set -e
cd /app

mkdir -p storage/framework/cache/data storage/framework/sessions storage/framework/views storage/logs
if [ -n "$DB_DATABASE" ] && [ ! -f "$DB_DATABASE" ]; then
  touch "$DB_DATABASE"
fi

php artisan migrate --force --no-interaction
php artisan optimize

exec frankenphp run --config /etc/frankenphp/seo.Caddyfile
