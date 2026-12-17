# The WhatsApp assistant

Customers who write to the Pastatrade101 WhatsApp number are answered by the portal. They start from the "Chat on WhatsApp" buttons on pastatrade101.com (in each page's closing and floating at the bottom right) and the floating one on SEO Check. It asks one question at a time, mostly with buttons and lists they tap, and ends with a request in **/admin/quotes** and an alert to the owner. It uses rules only, no AI: every reply is the next step of a script.

The chat, in English or Kiswahili:

1. **Welcome and menu.** A list: New website, Improve my website (SEO), Mobile app, Graphics & motion design, Something else, Talk to a person, and a switch to the other language. A first message that names a service ("nahitaji tovuti", "my website is not on Google") skips the menu.
2. **The service's questions.**

   | Service | Questions |
   |---|---|
   | Website | Type of website (list), when to start (buttons) |
   | SEO | The site's address (or "No website yet"); a **free SEO check starts at once** and its link comes with the next question, what matters most (buttons) |
   | App | Android, iPhone or both, when to start |
   | Graphics & motion design | What they need (list: logo, flyers & posters, social media designs, motion & video ads, full brand kit); **a few photos of that kind of work** (see below); when to start |
   | Something else | A few words of their own, when to start |

3. **Name.** One tap on their WhatsApp profile name, or they type one.
4. **Summary.** The buttons are Send request, Change something (a list of their answers, one to change) and Talk to a person.
5. **Sent.** The request goes into quote requests (marked WhatsApp, with the chat link and every answer). The owner gets a WhatsApp alert (the quote alert) and a phone push that opens the chat. The customer gets a thank-you, when to expect a reply (in or out of working hours, East Africa Time), and the link to the work section of pastatrade101.com (`https://pastatrade101.com/#work`; the site has no separate work page).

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

- **Questions mid-chat.** Price, how long, payment and examples of work get a prepared answer, then the same question again. Examples of work ("portfolio", "your work", "kazi zenu") also get up to 3 work samples first. They are in `config/whatsapp_assistant.php` under `faq`. **Check they say what you want before switching on.**
- **Typed instead of tapped.** Typed answers are matched to the options in either language ("online shop", "mwezi huu", "2").
- **One reminder** goes 2 hours after the last question if they went quiet.
- **Unfinished.** A chat is closed 6 hours after the last message. If a service was chosen, the owner is alerted, with about 18 hours of WhatsApp's reply window still left to write to them. If they tap the old list later that day, the chat carries on where it was.

## Work samples (admin › Assistant › Our work)

Pastory's real designs reach the customer inside WhatsApp, as photos, not links. The files stay on the portal; WhatsApp downloads each one once when it is sent, from `https://seo.pastatrade101.com/media/work/{id}-{hash}.{jpg|png|mp4}`, and the customer gets a normal photo message.

- **When they go out.** After a pick in "What do you need?", the first 3 shown samples of that kind (`WHATSAPP_ASSISTANT_SAMPLES`), in the page's order, then the next question. The last caption adds "More of our work: https://pastatrade101.com/#graphics". Asking for examples sends up to 3 of the kind they picked, else one of each kind in the list's order, then the prepared answer with the link. A chat never gets the same sample twice, and a kind's samples only once ("Change something" or a new start from the menu resends nothing). A kind with no samples carries on as before. Samples never take the room the remaining questions need under the chat's message limit.
- **Captions** are in the chat's language, else English, else none.
- **Order of arrival.** WhatsApp downloads a photo before delivering it, so a question sent right after could arrive first. The first message after samples waits until 5 seconds have passed since the last one (`WHATSAPP_ASSISTANT_SAMPLES_PAUSE`). (Not tried: putting the last photo in the question's header. One broken file would then stop the question itself, and list questions cannot carry a photo.)
- **The page.** Add work (one file or several, a kind, optional captions in English and Kiswahili), reorder with the arrows, hide or show, edit, delete. Files go up one per request with progress, because the server takes at most 24 MB per request. Only what WhatsApp accepts is kept: **JPG or PNG up to 5 MB** (RGB, 8-bit) and **MP4 up to 16 MB with H.264 video and AAC sound** (or none), read from the file itself. Anything else is refused with the fix ("Export it again with the H.264 codec"). Nothing is converted on the server. The same file twice is refused.
- **Videos** go out as `{type: 'video', link, caption?}`, the same shape as a photo, while `WHATSAPP_ASSISTANT_VIDEOS=on` (on in production since 17 Dec, when Makutano Connect began sending video messages). With it off, a kind with only videos (motion) behaves as empty.
- **When WhatsApp cannot fetch a file** (Meta's 131053 and similar, or Connect refusing the link), the sample shows the error on Our work and is skipped until Pastory clears it (Try it again) or replaces it. Failures that are not the file's fault (the customer's phone, no credits, the window closed) do not count. The assistant page warns while any sample is skipped.
- **The address** has the first 16 characters of the file's SHA-256, so a new file always gets a new address (WhatsApp and phones cache by address). It needs no sign-in and never expires (a queued reply can be retried minutes later), sets no cookie, and answers 404 once a sample is hidden or deleted. Files are in `storage/app/private/work-samples` on the `web_storage` volume, never in the image.
- **On pastatrade101.com.** The same uploads fill the home page's Graphics & motion section (`#graphics`), like the client reviews: tabs by kind, photos and videos. `GET /api/work` (public, no sign-in, cached 5 minutes, `Access-Control-Allow-Origin: *`) lists every shown sample, videos and samples WhatsApp could not fetch included, by kind in the list's order, then in the page's order. The site's build puts the list into the page and the browser refreshes it, so an upload shows within minutes and a hidden one goes. No sample shown, no section. Each photo also has light WebP copies for the site (`…-sm.webp`, 640 px wide, for a tile; `…-lg.webp`, up to 1600 px, for the full view), made with GD on the first request and kept in `work-samples/web/` (a 476 KB flyer: 52 KB and 131 KB); WhatsApp keeps the original, as it takes only JPG and PNG. Its Motion & video tab also shows the latest Shorts and videos of the owner's YouTube channel (`config/services.php` → `youtube`), from `GET /api/youtube`: YouTube's public feeds, no key, kept 30 minutes, the last good list kept when YouTube does not answer; they play in the site's viewer from youtube-nocookie.com. The site's code is `assets/graphics.js` in portfolio-site. Everything about it (addresses, both APIs, the site, the phone app's proposed Our work tab): [graphics-and-youtube.md](graphics-and-youtube.md).
- **Cost.** Each sample is one WhatsApp message, one Connect credit. The page says so. Never a whole group: at most 3 per pick.

## Settings (`web/.env`)

| Setting | Default | What it does |
|---|---|---|
| `WHATSAPP_ASSISTANT` | off | `on` answers customers. While off, Connect's events are still checked and kept, so /admin/whatsapp shows that the webhook works. |
| `WHATSAPP_ASSISTANT_IGNORE` | empty | Numbers it never answers (staff, test phones), comma-separated. The alert numbers (`SITE_ALERT_WHATSAPP`) are always left out. |
| `WHATSAPP_ASSISTANT_REMIND_MINUTES` | 120 | When the one reminder goes. |
| `WHATSAPP_ASSISTANT_SAMPLES` | 3 | Work samples sent after a design pick or a question about examples. 0 sends none. |
| `WHATSAPP_ASSISTANT_VIDEOS` | off | `on` once Makutano Connect can send video messages; until then only photos are sent. |
| `WHATSAPP_ASSISTANT_SAMPLES_PAUSE` | 5 | Seconds the next message waits after the last sample, so it does not arrive before the photos. |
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

Every message the assistant sends uses one Connect message credit, like any other, work samples included. A typical chat to a request is 6 to 8 messages, plus up to 3 samples for a design request. Inside the 24-hour window, which a customer opens by writing first, these are free-form messages; no templates are needed. With no credits left, replies fail (shown on /admin/whatsapp) and nothing else breaks.

## How it works

- `POST /api/connect/events` (`ConnectWebhookController`) checks the HMAC signature (`X-Connect-Timestamp` + `X-Connect-Signature`, or the Stripe-style `X-Makutano-Signature`, at most 5 minutes old). It keeps each event once, by Connect's event id, so a redelivery does nothing. Then it queues the chat.
- `ProcessWhatsAppChat` (queue `whatsapp-bot`, the same worker as the alerts, which it goes before) runs `App\Assistant\Processor`: one chat at a time under a lock, its events in order. Each event is handled in one transaction with the replies it queues in the outbox (`whatsapp_bot_messages`).
- `Outbox` sends the replies oldest first through Connect, each with its own Idempotency-Key, so a retry never sends twice. A refusal that will not change (no credits, a bad message, the window closed) fails that reply only. A busy Connect is retried, keeping the order.
- `Conversation` is the script, `Script` builds WhatsApp's buttons, lists and photo messages, and `Leads` makes the quote request and the owner's alerts. `WorkSamples` checks and keeps sample files (`App\Support\Mp4` reads a video's codecs without ffmpeg) and picks the ones to send; `GET /media/work/…` (`WorkSampleFileController`) serves them; the admin page is `WorkSampleController`.
- `php artisan whatsapp:assistant` runs every minute in the web container. It re-queues anything left behind, sends reminders, closes unfinished chats, and deletes events after 30 days and outbox rows after 90.

**Kept:** each chat's answers (the leads, in `whatsapp_bot_sessions`); Connect's events, which hold the customer's text, for 30 days; the assistant's messages for 90 days.
