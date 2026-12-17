# WhatsApp on the portal

The Pastatrade101 WhatsApp number is held by Makutano Connect, in the workspace **Pastatrade101**. The portal uses it in two ways, both through the key in `web/.env` (`MAKUTANO_CONNECT_KEY`):

1. **Chats in the phone app.** The Makutano Sites app shows a Chats tab with the number's inbox, read and answered through Connect.
2. **WhatsApp alerts.** Every portal alert (a new SEO check, new email, a quote request, a client review) also goes to the owner's WhatsApp, as an approved template.

Connect itself pushes new WhatsApp messages to the app (topic `chats`); the portal sends nothing for chats.

A third use, the **WhatsApp assistant** that answers customers and guides them to a request, has its own page: [whatsapp-assistant.md](whatsapp-assistant.md).

## Settings (`web/.env`)

| Setting | Default | What it does |
|---|---|---|
| `SITE_APP_WHATSAPP` | off | `on` shows the Chats tab and its reply box (`ai_conversations.view`, `ai_conversations.handoff` in `/api/auth/me`) and adds `chats` to the topics a phone signs up for. |
| `SITE_ALERT_WHATSAPP` | empty | The owner's number(s), comma-separated, at most 5. `0712…`, `712…` and `+255 712…` all become `255712…` (Connect adds no country code). Keep numbers in the server's `.env` only. |
| `SITE_ALERT_WHATSAPP_TEMPLATE` | empty | The template's name as approved in Connect. Alerts are off unless this and a number are set. |
| `SITE_ALERT_WHATSAPP_LANG` | `en` | The template's language. |
| `SITE_ALERT_WHATSAPP_EVENTS` | `check,mail,quote,review` | Which alerts go by WhatsApp. |
| `SITE_ALERT_WHATSAPP_MAX_PER_HOUR` | 20 | A cap on messages per hour. Each one spends a message credit, and the public check page can fire often; past the cap alerts are skipped, with one log line. |

**The key's scopes.** Phone alerts need only `customers:write`. Chats need `conversations:read` and `whatsapp:read`. Replies and alerts need `whatsapp:send`.

**Never turn `SITE_APP_WHATSAPP` on with a key that lacks `conversations:read`.** Connect refuses the whole phone registration when it asks for `chats`, so every phone alert would stop.

Change settings with `deployment/set-env.sh`, which backs the file up and never prints a value, then restart the web container:

```sh
sh deployment/set-env.sh web/.env SITE_APP_WHATSAPP=on
docker compose -f deployment/docker-compose.yml -f deployment/docker-compose.shared-caddy.yml --env-file deployment/.env up -d --no-deps --force-recreate seo-web
```

## The alert template

Submit it in Connect: Pastatrade101 › WhatsApp › Templates, category **Utility**, language **English**, name `portal_alert` (any name works if `SITE_ALERT_WHATSAPP_TEMPLATE` matches):

```
Pastatrade101 portal: {{event}}.
{{details}}
Open {{link}} to see it in the portal.
```

- Meta refuses a variable at the very start or end of the body, hence the fixed words around them.
- The portal fills the three variables in this order:

| Alert | event | details | link |
|---|---|---|---|
| Check | New SEO check: example.com | what brings the visitor · the URL | /admin/checks |
| Mail | New email from <sender> | Subject: <subject> (never the text) | /admin/mail?thread=<id> |
| Mail, more than 5 at once | 6 new emails | To info@… | /admin/mail |
| Quote | New quote request from <name> | site · email | /admin/quotes |
| Review (first time only) | New client review from <name> | ★★★★★ · project, company or the first 120 characters | /admin/reviews |

Each variable is made one line, never empty ("—"), at most 200 characters.

## How alerts are sent

- **One job per alert per number.** The job is `App\Jobs\SendWhatsAppAlert`, on the `database` connection, queue `whatsapp`. The container's start script runs a worker for it (`queue:work database --queue=whatsapp`).
- **Retries are harmless.** The body comes only from what was stored at queue time, and the `Idempotency-Key` `seo-portal-wa-<event>-<id>-<number>` makes Connect send it once.
- **Given up at once:**
  - 422 `VALIDATION_ERROR`;
  - 422 `WHATSAPP_POLICY_BLOCKED` with reason `OPTED_OUT` or `SERVICE_WINDOW_CLOSED`;
  - a 502 naming WhatsApp's `(#132xxx)` template errors.
- **Tried again** after 1 min, 5, 15, 1 h and 3 h (6 tries): everything else, including timeouts, 5xx, 402 `NO_MESSAGE_CREDITS` and a template still in review. Jobs that end up failed are in `failed_jobs`.
- **What the log keeps.** Sends are logged by event and id, never the text or the number.

## The phone app's routes (`/api/whatsapp/*`)

These answer in the shapes the app already reads from Zamunda:

- `connection` and `connection/test`
- `conversations`, with previews for the newest 25 chats and search by name or 3+ digits
- `conversations/{id}`, with `session_window_open` (the last message in is under 24 h old). Each message has `media` (null for plain text): `{type: image | video | sticker | audio | document, url, mime_type, caption, filename}`, from Connect's `media`. `url` is the public link for what the business sent (the app fetches it without its sign-in), else this site's `messages/{id}/media`
- `messages/{id}/media`: what a customer sent (a photo, video, voice note, sticker or file), fetched from Connect (`GET /whatsapp/messages/{id}/media`, which gets it from WhatsApp) with this site's key and streamed to the app, never kept here. Photos (not SVG), video and sound open inline, anything else downloads; `nosniff` and a sandboxing CSP. For what the business sent, Connect's redirect is followed without the key, https only. Connect's 404 ("WhatsApp no longer has this file.") reaches the app as 404. The app keeps its own copy, as each fetch is one Connect request
- `conversations/{id}/read`, which clears Connect's unread count; best effort, and it always answers OK
- `templates`, approved and enabled ones only
- `send`, text or an approved template

**Done in Connect.** Changing a chat, notes and managing templates answer 409 `managed_by_makutano_connect`.

**Connect errors.** A key Connect refuses comes back as 502, never 401, so the app does not sign the person out. Connect unreachable is 504. With the switch off or no key, the site answers "not linked".

## Switching on, in order

1. Deploy with `SITE_APP_WHATSAPP` off and no alert number. Nothing changes for the phone.
2. Install a Pastatrade101 key with `customers:write, conversations:read, whatsapp:read, whatsapp:send`, then revoke the old one.
3. Set `SITE_APP_WHATSAPP=on` and restart seo-web. The Chats tab appears, and phones ask for chat alerts on their next start.
4. Once Meta approves the template, set `SITE_ALERT_WHATSAPP` and `SITE_ALERT_WHATSAPP_TEMPLATE` and restart seo-web. Alerts start.

The Pastatrade101 workspace's trial has about 100 messages, ending 30 Dec 2026. Steady alerts need a message package.
