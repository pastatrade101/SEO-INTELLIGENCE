# Mail module

The business mailboxes (info@pastatrade101.com, on Hostinger Email) read inside the portal at
**Admin → Mail**, and on the **Makutano Sites** phone app's Mail tab. Quote requests from the
portfolio and from SEO Check arrive at info@, so they can be read and filed in one place.

Step 1 (this module): read, search, mark read/unread, flag, archive, junk, trash, delete from Trash,
attachments, conversation status, new-mail alerts on the phone. Step 2 (later): reply, forward, new
mail, sending through SMTP, signature. Until then `can_send` is false everywhere and the admin offers
"Reply in your e-mail app" (a mailto link).

## How it works

- **Reading.** `php artisan mail:sync` runs every minute in the web container
  (`deployment/docker/web-entrypoint.sh`) and reads each mailbox whose turn it is (every
  `MAILBOX_SYNC_MINUTES`, default 2). It opens folders with `EXAMINE` and fetches with
  `BODY.PEEK[]`, so reading here never marks mail read on the server. New mail is fetched in batches
  of 40; older mail inside the chosen window (30 / 90 / 365 days / everything) is brought in newest
  first, 400 messages a pass. A folder whose UIDVALIDITY changed is read again without doubles.
- **Two ways.** Read/flag changes made in webmail come back on the next pass. Changes made here show
  at once, are queued (`mail_actions`) and written to the server at the start of the next pass;
  `pending_until` keeps them from being undone by an older server state. Mail deleted in webmail
  leaves the portal.
- **Conversations** are built only from Message-ID / In-Reply-To / References (`mail_refs`), never
  from subjects. A reply that arrives before its parent joins it later; two conversations that a
  message links are merged.
- **Weekly monitor tests.** Replies to the contact-form test ("SITE MONITOR TEST", `SM-XXXXXXXX`)
  are kept out of the inbox and counted under **Test messages**. They never push.
- **Alerts.** Only fresh mail in an inbox that was already read once, not sent by the mailbox itself,
  not automatic (auto-replies, bulk), not a test. Sender and subject only, never the text. More than
  five at once become one "N new emails" alert. Sent through Makutano Connect
  (`MAKUTANO_CONNECT_KEY`) to every portal admin's registered phones, topic `mail`.
- **Failures.** A connection problem is retried after 1, 2, 5, 15, 30, 60 minutes. A refused
  password, a refused server name or a missing key waits until the mailbox settings are fixed
  (Admin → Mail → Mailboxes → Fix settings).

## Safety

- Mailbox passwords are typed by the owner in Admin → Mail → Mailboxes, sealed with AES-256-GCM
  (`MAILBOX_SECRET_KEY`, the mailbox id as associated data) and never returned: not in a page, an API
  answer, a log, an audit row or a push. Rotating the key: set the new key, the old one as
  `MAILBOX_SECRET_KEY_PREVIOUS`, let every mailbox be read once, then remove the old key.
- Server names only (no IP addresses, no internal names), ports 993/143 for IMAP; every address the
  name resolves to must be public. The connection goes to the checked address, with the certificate
  checked against the name, TLS 1.2 or 1.3 only.
- HTML mail is cleaned (no scripts, forms, frames, event handlers, `javascript:` links, `url()` in
  styles) and shown in a sandboxed frame with its own Content-Security-Policy. Pictures from the
  internet are held back until "Show pictures"; pictures sent inside the mail are shown.
- Attachments download as `application/octet-stream` with the real type in `X-Content-Type`,
  `nosniff`, `no-store` and a sandbox CSP. They are fetched from the mail server when asked, not stored.
- No AI reads mail content.

## Phone app (Makutano Sites)

The app signs in at `https://seo.pastatrade101.com` with a portal admin's Supabase account. It gets
a bearer token (`pt_…`, stored only as a SHA-256 hash, `MAILBOX_APP_TOKEN_DAYS`, default 90) and
permissions `["mail.view"]`, so it shows Mail and More only. A cookie never counts on `/api`.

| Method | Path | Notes |
| --- | --- | --- |
| GET | `/api/health` | `data.service = "seo-check"` |
| GET | `/api/branding` | site name, PNG logo |
| POST | `/api/auth/login` | `{email, password, device_name?}` → `data.token`, `data.user` |
| GET | `/api/auth/me` | same user fields, plus `exp` |
| POST | `/api/auth/logout` | ends this token |
| POST / DELETE | `/api/devices` | phone registration for alerts (409 `not_linked` without a Connect key) |
| GET | `/api/mail/overview` | accounts, folders, `can_send`, outbox counts |
| GET | `/api/mail/threads` | `box, account_id, folder_id, q, unread, cursor, limit` → `threads, next_cursor` |
| GET | `/api/mail/threads/{id}` | `?images=<message ids>` shows held-back pictures |
| PATCH | `/api/mail/threads/{id}` | `{status: open/pending/closed}` |
| POST | `/api/mail/actions` | `{action, thread_ids?, message_ids?, target_folder_id?}`; `delete` only from Trash (`not_in_trash`) |
| POST | `/api/mail/accounts/{id}/sync` | pull to refresh |
| GET | `/api/mail/attachments/{id}` | the file |
| GET | `/api/mail/contacts`, `/outbox`, `/assignees`, `/templates` | small lists (outbox and templates empty in step 1) |

Every answer is `{success, message, data}`; errors are `{success: false, message, errors: [{code}]}`.
A 401 signs the phone out. `/api/v1/*` and `/health/*` still go to the engine
(`deployment/docker/web.Caddyfile`).

## Setting it up on the server

1. Back up the web schema (as for every deploy).
2. Generate the key on the server and add it to `web/.env` (never paste it anywhere else):
   `echo "MAILBOX_SECRET_KEY=$(openssl rand -base64 32)" >> web/.env`
3. Rebuild and restart `seo-web` (the migration adds the `mail_*` and `app_tokens` tables, RLS on,
   no access for Supabase's API roles).
4. In Admin → Mail → Mailboxes, **Connect a mailbox**: Hostinger Email, the address, its password,
   **Test connection**, then **Connect**. The first mail shows within a minute or two.
5. Optional, for phone alerts: a Makutano Connect business for Pastatrade101, its API key as
   `MAKUTANO_CONNECT_KEY`, restart `seo-web`.

## Local development

`MAILBOX_DEV_FAKE=true` (local or testing only) lets a server name ending in `.fake-mail.test` use a
pretend mailbox kept in `storage/app/fake-mail`, filled with eight sample mails on example.test
addresses. Tests use the in-memory version (`tests/Feature/MailboxTest.php`,
`tests/Feature/SiteAppApiTest.php`, `tests/Unit/MailboxPartsTest.php`).
