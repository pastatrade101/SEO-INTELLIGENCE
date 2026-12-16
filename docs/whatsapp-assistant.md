# The WhatsApp assistant

Customers who write to the Pastatrade101 WhatsApp number are answered by the portal. They start from the "Chat on WhatsApp" buttons on pastatrade101.com (in each page's closing and floating at the bottom right) and the floating one on SEO Check. It asks one question at a time, mostly with buttons and lists they tap, and ends with a request in **/admin/quotes** and an alert to the owner. It uses rules only, no AI: every reply is the next step of a script.

The chat, in English or Kiswahili:

1. **Welcome and menu.** A list: New website, Improve my website (SEO), Mobile app, Logo & design, Something else, Talk to a person, and a switch to the other language. A first message that names a service ("nahitaji tovuti", "my website is not on Google") skips the menu.
2. **The service's questions.**

   | Service | Questions |
   |---|---|
   | Website | Type of website (list), when to start (buttons) |
   | SEO | The site's address (or "No website yet"); a **free SEO check starts at once** and its link comes with the next question, what matters most (buttons) |
   | App | Android, iPhone or both, when to start |
   | Logo & design | What they need (list), when to start |
   | Something else | A few words of their own, when to start |

3. **Name.** One tap on their WhatsApp profile name, or they type one.
4. **Summary.** The buttons are Send request, Change something (a list of their answers, one to change) and Talk to a person.
5. **Sent.** The request goes into quote requests (marked WhatsApp, with the chat link and every answer). The owner gets a WhatsApp alert (the quote alert) and a phone push that opens the chat. The customer gets a thank-you, when to expect a reply (in or out of working hours, East Africa Time), and the portfolio link.

Each request is scored by how soon they want to start: this month is **hot** (🔥 in the alert), 1 to 3 months is warm, just exploring is cold.

## When a person takes over

The assistant steps aside, and stays quiet in that chat for 7 days:

- **A person replies,** from Connect's inbox or the phone app. Connect reports every message sent; one the assistant did not send was written by a person.
- **The customer asks for one,** by tapping "Talk to a person" or writing "person", "mtu", "call me", "ongea na mtu" and the like. The owner is alerted.
- **The assistant cannot help:** three wrong answers in a row, a voice note, photo or file, or 14 assistant messages in one chat. The owner is alerted.
- **A person was already writing to this customer** in the last 7 days. The assistant never steps in, and it never answers the owner's alert numbers or `WHATSAPP_ASSISTANT_IGNORE`.

Typing **menu** (or anza) always starts again. **stop** (or acha) ends it until they write menu. After a request is sent, a second message gets one "Pastory has your request" note, then nothing more until a person answers.

**Let the assistant answer again.** /admin/whatsapp has a button on a chat that is with a person: their next message starts a new chat with the assistant.

## On the way

- **Questions mid-chat.** Price, how long, payment and examples of work get a prepared answer, then the same question again. They are in `config/whatsapp_assistant.php` under `faq`. **Check they say what you want before switching on.**
- **Typed instead of tapped.** Typed answers are matched to the options in either language ("online shop", "mwezi huu", "2").
- **One reminder** goes 2 hours after the last question if they went quiet.
- **Unfinished.** A chat is closed 6 hours after the last message. If a service was chosen, the owner is alerted, with about 18 hours of WhatsApp's reply window still left to write to them. If they tap the old list later that day, the chat carries on where it was.

## Settings (`web/.env`)

| Setting | Default | What it does |
|---|---|---|
| `WHATSAPP_ASSISTANT` | off | `on` answers customers. While off, Connect's events are still checked and kept, so /admin/whatsapp shows that the webhook works. |
| `WHATSAPP_ASSISTANT_IGNORE` | empty | Numbers it never answers (staff, test phones), comma-separated. The alert numbers (`SITE_ALERT_WHATSAPP`) are always left out. |
| `WHATSAPP_ASSISTANT_REMIND_MINUTES` | 120 | When the one reminder goes. |
| `CONNECT_WEBHOOK_SECRET` | empty | Only for a webhook made by hand in Connect's dashboard. The register command stores its own. |
| `SEO_CHAT_WHATSAPP` | empty | The business number. Set, every public page of SEO Check gets a floating "Chat on WhatsApp" button (bottom right; round on a phone) that opens it with "Hello Pastatrade101, I need help with my website SEO." ready, which takes the chat straight to the SEO questions. It hides while another WhatsApp link is on the screen or a field has focus. |

Every word the customer sees, the services, the questions, the keywords and the prepared answers are in **`web/config/whatsapp_assistant.php`**, in English and Kiswahili. A test checks that every title fits WhatsApp's limits (button 20 characters, list row 24, description 72). Titles are cut safely anyway.

## Switching it on

It needs everything the [phone app chats](whatsapp.md) need. The key needs `conversations:read`, `whatsapp:read` and `whatsapp:send`, and webhooks must be on the Connect plan. Then:

```sh
# 1. The webhook: Connect sends message.received, message.sent and message.failed to
#    https://seo.pastatrade101.com/api/connect/events, signed. The secret is stored encrypted, never printed.
docker compose … exec seo-web php artisan whatsapp:webhook --register
docker compose … exec seo-web php artisan whatsapp:webhook          # shows what Connect has

# 2. Switch on, then restart the web container.
sh deployment/set-env.sh web/.env WHATSAPP_ASSISTANT=on WHATSAPP_ASSISTANT_IGNORE=<staff numbers>
docker compose … up -d --no-deps --force-recreate seo-web
```

Then write to the number from a phone that is not in the ignore list, and watch /admin/whatsapp. Its set-up card shows what is missing, the last event from Connect, and replies that could not be sent.

## Credits

Every message the assistant sends uses one Connect message credit, like any other. A typical chat to a request is 6 to 8 messages. Inside the 24-hour window, which a customer opens by writing first, these are free-form messages; no templates are needed. With no credits left, replies fail (shown on /admin/whatsapp) and nothing else breaks.

## How it works

- `POST /api/connect/events` (`ConnectWebhookController`) checks the HMAC signature (`X-Connect-Timestamp` + `X-Connect-Signature`, or the Stripe-style `X-Makutano-Signature`, at most 5 minutes old). It keeps each event once, by Connect's event id, so a redelivery does nothing. Then it queues the chat.
- `ProcessWhatsAppChat` (queue `whatsapp-bot`, the same worker as the alerts, which it goes before) runs `App\Assistant\Processor`: one chat at a time under a lock, its events in order. Each event is handled in one transaction with the replies it queues in the outbox (`whatsapp_bot_messages`).
- `Outbox` sends the replies oldest first through Connect, each with its own Idempotency-Key, so a retry never sends twice. A refusal that will not change (no credits, a bad message, the window closed) fails that reply only. A busy Connect is retried, keeping the order.
- `Conversation` is the script, `Script` builds WhatsApp's buttons and lists, and `Leads` makes the quote request and the owner's alerts.
- `php artisan whatsapp:assistant` runs every minute in the web container. It re-queues anything left behind, sends reminders, closes unfinished chats, and deletes events after 30 days and outbox rows after 90.

**Kept:** each chat's answers (the leads, in `whatsapp_bot_sessions`); Connect's events, which hold the customer's text, for 30 days; the assistant's messages for 90 days.
