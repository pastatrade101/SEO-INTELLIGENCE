#!/bin/sh
# Starts the SEO Check web app: storage folders, the database migrations (PostgreSQL on the
# server's Supabase, or a SQLite file), Laravel's caches (config, routes, views), the hourly
# cleanup, the mail module's one-minute loop, then FrankenPHP. Runs as www-data.
set -e
cd /app

mkdir -p storage/framework/cache/data storage/framework/sessions storage/framework/views storage/logs
if [ "${DB_CONNECTION:-sqlite}" = "sqlite" ] && [ -n "$DB_DATABASE" ] && [ ! -f "$DB_DATABASE" ]; then
  touch "$DB_DATABASE"
fi

php artisan migrate --force --no-interaction
php artisan optimize

# Hourly, from start: delete checks past the keep time (admin setting, else SEO_KEEP_HOURS,
# default 24) with the engine data for their sites, then the client site monitor's work
# (daily roll-ups, renewal reminders, monthly reports; each catches up on missed hours).
# A sleeping shell costs almost nothing; PHP runs only for the seconds the work takes.
# Output has counts only.
(
  while :; do
    php artisan seo:prune --no-interaction || true
    php artisan monitor:run --no-interaction || true
    sleep 3600
  done
) &

# Every minute: the mail module reads the mailboxes whose turn it is and writes back changes made
# in the portal (docs/mail-module.md). MAILBOX_SYNC=off makes it a no-op.
(
  sleep 20
  while :; do
    php artisan mail:sync --no-interaction || true
    sleep 60
  done
) &

exec frankenphp run --config /etc/frankenphp/seo.Caddyfile
