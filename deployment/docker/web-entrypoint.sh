#!/bin/sh
# Starts the SEO Check web app: storage folders, the database migrations (PostgreSQL on the
# server's Supabase, or a SQLite file), Laravel's caches (config, routes, views), the hourly
# cleanup, the mail module's one-minute loop and its instant-mail watcher, the WhatsApp worker
# (assistant and alerts) and the assistant's one-minute upkeep, then FrankenPHP. Runs as www-data.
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

# Instant mail and sending: one long-running process keeps an IMAP IDLE line open to each inbox and
# reads new mail the moment it lands, and sends queued mail once its "Undo send" seconds are over
# (checking every two seconds). It exits every 6 hours (or on a dropped database) and is started again.
(
  sleep 30
  while :; do
    php artisan mail:idle --no-interaction || sleep 30
    sleep 5
  done
) &

# WhatsApp (docs/whatsapp.md, docs/whatsapp-assistant.md): one worker answers customers through the
# WhatsApp assistant first (queue whatsapp-bot), then sends the owner's alerts (queue whatsapp),
# all through Makutano Connect, retrying what failed. With nothing switched on it only looks at
# the jobs table every few seconds. It exits every hour and is started again.
(
  sleep 40
  while :; do
    php artisan queue:work database --queue=whatsapp-bot,whatsapp --max-time=3600 --sleep=2 --no-interaction || sleep 30
    sleep 5
  done
) &

# Every minute: the WhatsApp assistant's upkeep (reminders, unfinished chats, retries, old rows).
# A no-op apart from the cleanup while WHATSAPP_ASSISTANT is off.
(
  sleep 50
  while :; do
    php artisan whatsapp:assistant --no-interaction > /dev/null || true
    sleep 60
  done
) &

exec frankenphp run --config /etc/frankenphp/seo.Caddyfile
