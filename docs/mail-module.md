# Mail module

The business mailboxes (info@pastatrade101.com, on Hostinger Email) read inside the portal at
**Admin → Mail**, and on the **Makutano Sites** phone app's Mail tab. Quote requests from the
portfolio and from SEO Check arrive at info@, so they can be read and filed in one place.

Step 1: read, search, mark read/unread, flag, archive, junk, trash, delete from Trash, attachments,
conversation status, new-mail alerts on the phone. Step 2: write like webmail: **Compose**, **Reply**,
**Reply all**, **Forward** (with the original's files), attachments, the mailbox's signature, drafts
saved as you write and kept in the mailbox's Drafts folder, **Undo send**, the copy in Sent, and an
**Outbox** for what is on its way or could not be sent. Keys in the admin: `c` new message, `r` reply,
`a` reply all, `f` forward. A mailbox without an outgoing server (SMTP) stays read only
(`can_send` false).

## How it works

- **Reading.** `php artisan mail:sync` runs every minute in the web container
  (`deployment/docker/web-entrypoint.sh`) and reads each mailbox whose turn it is (every
  `MAILBOX_SYNC_MINUTES`, default 2). It opens folders with `EXAMINE` and fetches with
  `BODY.PEEK[]`, so reading here never marks mail read on the server. New mail is fetched in batches
  of 40; older mail inside the chosen window (30 / 90 / 365 days / everything) is brought in newest
  first, 400 messages a pass. A folder whose UIDVALIDITY changed is read again without doubles.
- **Instant mail (IMAP IDLE).** `php artisan mail:idle`, kept running by the web container, holds one
  IDLE line open to each connected inbox (opened read-only with `EXAMINE`). When the server announces
  new mail (`* n EXISTS`), or a change made in webmail (`EXPUNGE`, `FETCH`), the mailbox is read
  within about two seconds and the phone alert goes out. The line is renewed every 10 minutes
  (servers drop an IDLE after ~30); a dropped line is opened again after 5 s, then 15 s, 1, 5 and
  15 minutes, and the mailbox is read once in case mail came meanwhile. A refused password waits for
  new settings; a server without IDLE keeps the scheduled read alone. The scheduled read stays as the
  safety net either way. Mailboxes shows "Instant" on a mailbox whose line is open.
  `MAILBOX_IDLE=off` turns it off.
- **Two ways.** Read/flag changes made in webmail come back on the next pass. Changes made here show
  at once, are queued (`mail_actions`) and written to the server at the start of the next pass;
  `pending_until` keeps them from being undone by an older server state. Mail deleted in webmail
  leaves the portal.
- **Conversations** are built only from Message-ID / In-Reply-To / References (`mail_refs`), never
  from subjects. A reply that arrives before its parent joins it later; two conversations that a
  message links are merged.
- **Weekly monitor tests.** Replies to the contact-form test ("SITE MONITOR TEST", `SM-XXXXXXXX`)
  are kept out of the inbox and counted under **Test messages**. They never push.
- **Alerts.** Sent as soon as the mail is read: within seconds with the instant line, else at the
  next scheduled read. Only fresh mail in an inbox that was already read once, not sent by the mailbox itself,
  not automatic (auto-replies, bulk), not a test. Sender and subject only, never the text. More than
  five at once become one "N new emails" alert. Sent through Makutano Connect
  (`MAKUTANO_CONNECT_KEY`) to every portal admin's registered phones, topic `mail`.
- **Sending.** Send puts the message in the outbox (`mail_outbox`) with a fixed Message-ID and the
  request's idempotency key, so pressing Send twice, or a phone retrying, sends once. In the admin it
  waits `MAILBOX_UNDO_SECONDS` (default 10) for **Undo**, which turns it back into a draft; the phone
  sends at once. `mail:idle` sends due messages every ~2 s (`mail:sync` each minute as the backstop)
  through the mailbox's SMTP server (Hostinger: `smtp.hostinger.com:465`, filled in automatically),
  then saves the copy in Sent unless the server already filed one, and marks the original \Answered.
  A reply carries In-Reply-To and References, so it joins the conversation everywhere. "Sent" means the
  server answered 250, nothing less. A temporary refusal is retried after 1, 5, 20, 60 minutes; a
  refusal (5xx, wrong password) fails with the server's reason and **Try again**. A line cut after the
  message went out is marked "may already have reached them" and asks before sending again. A send
  stuck more than 10 minutes (a crash) is released and never sent twice blindly. Bcc never appears
  in the headers; the Sent copy keeps it for you. `MAILBOX_SEND=off` stops all sending (messages wait).
- **Drafts.** Saved about 4 s after you stop typing and when the popup closes; each save replaces the
  copy in the mailbox's Drafts folder (flagged \Draft), so webmail shows it too. Sending or Discard
  removes it. Attachments: 15 MB a file, 20 MB a message, no programs or scripts (`.exe`, `.js`,
  `.bat`, …); uploads that were never sent are deleted after 2 days. Uploads live in the container's
  storage, so a rebuild between upload and Send loses them (Send then says which file is missing).
- **Failures.** A connection problem is retried after 1, 2, 5, 15, 30, 60 minutes. A refused
  password, a refused server name or a missing key waits until the mailbox settings are fixed
  (Admin → Mail → Mailboxes → Fix settings).

### The site's own form mail out of Junk

The request form on pastatrade101.com and the SEO Check quote form send from `quotes@pastatrade101.com`, with the visitor as Reply-To, so that answering goes straight to them. Hostinger files that in Junk whenever the visitor's address is Gmail, Yahoo and the like ("from our domain, reply to a free mailbox"), although the mail passes SPF, DKIM and DMARC. Found 16 Dec 2026: every such lead was in Junk, while the form now sends to info@ only.

So the sync moves it back to the inbox (`App\Mailbox\JunkRescue`), and pushes it to the phone like new mail:

- only mail from a sender in `MAILBOX_RESCUE_FROM` (on the server: `quotes@pastatrade101.com`);
- only when the receiving server vouches for it: the topmost `Authentication-Results` header, written by a server whose name ends with `MAILBOX_RESCUE_SERVERS` (default `hostinger.io`), must say `dkim=pass` for the sender's own domain or `dmarc=pass` for it. A forged From, a "pass" lower down that came with the message, or one from another server stays in Junk;
- only mail newly found in Junk, so a message moved to Junk by hand stays there.

`php artisan mail:rescue-junk [--days=14]` does the same for mail already in Junk (it reads each one again without marking it read). The move reaches the server on the next pass, within two minutes. Log lines carry ids only.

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
permissions `["mail.view", "mail.send"]`, so it shows Mail and More only. A cookie never counts on `/api`.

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
| GET | `/api/mail/contacts`, `/assignees`, `/templates` | small lists (templates empty) |
| POST | `/api/mail/uploads?filename=…&type=…` | the file as the raw body → `data.id` (201); 15 MB, no programs |
| POST | `/api/mail/send` | see below → 202 `data.item` (200 with `replay: true` for the same key); sent at once |
| POST | `/api/mail/drafts` | same fields, saves a draft (`draft_id` to update) → `data.item` |
| DELETE | `/api/mail/drafts/{id}` | discard |
| GET | `/api/mail/outbox` | drafts, on its way, failed, and sent in the last 2 days |
| POST | `/api/mail/outbox/{id}/retry` | `{confirm_maybe_sent: true}` needed when `maybe_sent` (409 otherwise) |
| POST | `/api/mail/outbox/{id}/cancel` | only while still waiting |

Send and draft fields: `account_id`, `idempotency_key` (a new UUID per message, kept across retries of
the same send), `mode` (`new`, `reply`, `reply_all`, `forward`), `reply_to_message_id` (the message
answered or forwarded), `to` / `cc` / `bcc` (`[{name?, address}]`), `subject`, `body_text`,
`upload_ids`, `forward_attachment_ids` (files of the original kept on a forward), `draft_id`. A
conversation's answer (`/threads/{id}`) lists `outbox` (on its way or failed: `status`, `error`,
`maybe_sent`, `to`, `attempts`) and your `drafts`; the phone shows them under the conversation.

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
6. Sending (step 2): nothing to set for Hostinger; the outgoing server is filled in from the preset,
   and the step 2 migration fills it for a Hostinger mailbox connected before. **Test
   connection** then also signs in to the outgoing server and says "Nothing was sent". The web image
   raises PHP's upload limits (`zz-mail.ini`: 16 MB a file, 24 MB a request).

## Local development

`MAILBOX_DEV_FAKE=true` (local or testing only) lets a server name ending in `.fake-mail.test` use a
pretend mailbox kept in `storage/app/fake-mail`, filled with eight sample mails on example.test
addresses. Its outgoing server is `smtp.<same name>` (a mailbox on `imap.x.fake-mail.test` sends
through `smtp.x.fake-mail.test`): mail to the mailbox's own address lands in its inbox, addresses at
`refuse.example.test` are refused, at `later.example.test` asked to try later, at `cut.example.test`
cut off after the message (the "may already have reached them" case). Tests use the in-memory version
(`tests/Feature/MailboxTest.php`, `tests/Feature/MailSendTest.php`, `tests/Feature/MailIdleTest.php`,
`tests/Feature/SiteAppApiTest.php`, `tests/Unit/MailboxPartsTest.php`).
