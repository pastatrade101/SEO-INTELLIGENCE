# Graphics, work samples and YouTube on pastatrade101.com

What the portal does with Pastory's design work and his YouTube channel, for anyone building on it next: the
WhatsApp assistant, pastatrade101.com and the Makutano Sites phone app. State on 17 Dec 2026.

| Piece | State |
|---|---|
| Admin › Assistant › **Our work** (upload, order, hide, edit, delete) | Live |
| WhatsApp assistant sends photos and videos of real work after a design pick | Live. Videos on since 17 Dec (Connect sends `{type: 'video', link, caption?}`); no video samples uploaded yet |
| `GET /api/work`: the shown work, public | Live |
| Light WebP copies of each photo for the web | Live |
| `GET /api/youtube`: the channel's latest videos and Shorts, public | Live |
| pastatrade101.com `#graphics` section | Live |
| Phone app "Our work" tab | **Not built.** Proposed contract below |

## 1. How the pieces fit

```
Pastory ──upload──▶ Admin › Our work ──▶ work_samples table + private files
                                              │
              ┌───────────────────────────────┼──────────────────────────────┐
              ▼                               ▼                              ▼
  WhatsApp assistant              GET /api/work (public)        /media/work/{file} (public)
  sends photos via Connect        → pastatrade101.com           originals for WhatsApp,
                                    #graphics section            WebP copies for the web

YouTube public feeds ──▶ GET /api/youtube (public, cached) ──▶ the same section's Motion & video tab
```

| Code | What |
|---|---|
| `web/app/Assistant/WorkSamples.php` | Store, check, delete, pick for a chat, make the WebP copies (`web()`), failure rules |
| `web/app/Models/WorkSample.php` | `link()` (original), `webLink('sm'\|'lg')` |
| `web/app/Http/Controllers/Admin/WorkSampleController.php` | The admin page and its actions |
| `web/resources/js/pages/Admin/Work.jsx` | The admin page |
| `web/app/Http/Controllers/WorkSampleFileController.php` | `/media/work/{file}` |
| `web/app/Http/Controllers/Api/WorkApiController.php` | `GET /api/work` |
| `web/app/Http/Controllers/Api/YoutubeApiController.php` | `GET /api/youtube` |
| `web/config/whatsapp_assistant.php`, `web/config/services.php` (`youtube`) | Settings |
| portfolio-site `site/assets/graphics.js`, `tools/build.mjs` (`graphicsSection`) | The site's section |

## 2. Data: `work_samples`

Migration `2026_12_23_000001` (applied in production).

| Column | Meaning |
|---|---|
| `group` | `logo`, `flyers`, `social`, `motion` or `kit` (the assistant's "What do you need?" options, in that order) |
| `kind` | `image` or `video` |
| `path` | The file on the private disk, `work-samples/{sha256}.{ext}` |
| `name` | The file's original name, to recognise it in the admin |
| `mime`, `bytes`, `sha256` | Read from the file; the same file twice is refused |
| `caption_en`, `caption_sw` | Optional, up to 900 characters each |
| `position` | Order inside its group (the arrows renumber 1, 2, 3…) |
| `visible` | Hidden: not sent, not listed, its links answer 404 |
| `last_error`, `last_failed_at` | WhatsApp could not fetch it: skipped until cleared |

Accepted files: **JPG or PNG up to 5 MB** (RGB, 8-bit) and **MP4 up to 16 MB, H.264 + AAC**: what WhatsApp takes.
Nothing is converted on upload.

## 3. Files and addresses

| Address | What | Cache |
|---|---|---|
| `/media/work/{id}-{hash16}.{jpg\|png\|mp4}` | The original, what WhatsApp downloads | 1 day |
| `/media/work/{id}-{hash16}-sm.webp` | Photo, 640 px wide, for a tile | 1 day |
| `/media/work/{id}-{hash16}-lg.webp` | Photo, up to 1600 px wide (never wider than the original), for a full view | 1 day |

- `hash16` is the first 16 characters of the file's SHA-256, so a new file always gets a new address.
- No sign-in, no expiry, no cookie; 404 once the sample is hidden or deleted.
- The WebP copies are made with GD on the first request, kept in `work-samples/web/`, and deleted with the sample.
  A 476 KB flyer gives 52 KB and 131 KB. On a slow connection the original took 30–47 s; the tile copy about 2 s.
- No CORS header: an `<img>` or `<video>` can show them, a `fetch()` from another site cannot read them.

## 4. Public API (no sign-in, `Access-Control-Allow-Origin: *`)

The answer shape is the portal's usual `{ success, message, data }`.

### `GET /api/work`

Every shown sample, by group in the list's order, then by `position`. Cached 5 minutes. Max 120.

```json
{ "success": true, "message": "OK", "data": {
  "groups": [ { "key": "flyers", "title": "Flyers & posters", "count": 6 } ],
  "items": [ {
    "id": 2, "group": "flyers", "kind": "image",
    "url":   "https://seo.pastatrade101.com/media/work/2-145acb9c33116fc9.jpg",
    "thumb": "https://seo.pastatrade101.com/media/work/2-145acb9c33116fc9-sm.webp",
    "large": "https://seo.pastatrade101.com/media/work/2-145acb9c33116fc9-lg.webp",
    "caption": { "en": "TAUSI business licence flyer for PMO-RALG: …", "sw": "Kipeperushi cha Leseni ya Biashara, TAUSI (TAMISEMI): …" }
  } ],
  "count": 7 } }
```

`thumb` and `large` are `null` for a video.

### `GET /api/youtube`

The channel's latest long videos and Shorts, from YouTube's public feeds (no key): the uploads lists
`UULF…` (videos) and `UUSH…` (Shorts) of channel `services.youtube.channel_id`. Kept 30 minutes; when YouTube
does not answer, the last good list stays and it tries again in 5 minutes. Cached 15 minutes in browsers.

```json
{ "success": true, "message": "OK", "data": {
  "channel": "https://www.youtube.com/@pastatrade101",
  "videos": [ { "id": "EloiLnw9AuE", "title": "Trust Wallet kwa Mwanzo (2026): …", "published": "2026-11-18",
                "url": "https://www.youtube.com/watch?v=EloiLnw9AuE",
                "thumb": "https://i.ytimg.com/vi_webp/EloiLnw9AuE/hq720.webp",
                "fallback": "https://i.ytimg.com/vi/EloiLnw9AuE/hqdefault.jpg" } ],
  "shorts": [ { "id": "4fgsp0TJ1GU", "title": "Everyone Panics When Bitcoin Crashes. Few Understand Why.", "published": "2026-11-20",
                "url": "https://www.youtube.com/shorts/4fgsp0TJ1GU",
                "thumb": "https://i.ytimg.com/vi_webp/4fgsp0TJ1GU/maxresdefault.webp",
                "fallback": "https://i.ytimg.com/vi/4fgsp0TJ1GU/hqdefault.jpg" } ] } }
```

- **A Short's real cover.** YouTube keeps the cover Pastory chose only in `maxresdefault` (16:9, the 9:16 cover in
  the middle with blurred sides). Cropped to the middle in a 9:16 box (`object-fit: cover`), it shows the cover
  whole. The tall `oar1/2/3` images are frames YouTube picked, not the cover: do not use them.
- **A video's thumbnail** is `hq720` (16:9). Show it in a 16:9 box so nothing is cut.
- If `thumb` fails to load, use `fallback` (4:3, always there; crop to the middle the same way).
- **Hidden videos:** `services.youtube.hide` (`YOUTUBE_HIDE`, comma-separated ids; default `JPLJbtx5Hss`, the
  "Bitcoin Dropped" hook Short Pastory asked to remove). It applies at once; the next video fills the gap.
- Counts: `services.youtube.videos` (4) and `services.youtube.shorts` (8).

## 5. Admin (web, signed-in admin, session + CSRF)

| Route | Does |
|---|---|
| `GET /admin/whatsapp/work` | The page (Inertia): groups, samples, settings |
| `POST /admin/whatsapp/work` | Upload one file: multipart `file`, `group`, `caption_en?`, `caption_sw?` → 201 `{ sample }`, or 422 with the fix |
| `PATCH /admin/whatsapp/work/{id}` | `action`: `edit` (`group`, `caption_en`, `caption_sw`), `show`, `hide`, `up`, `down`, `retry` |
| `DELETE /admin/whatsapp/work/{id}` | Delete the row, and the file when no other row uses it |
| `GET /admin/whatsapp/work/{id}/file[?size=sm]` | The file for the page, private (the light copy with `size=sm`) |

These are for the web page only (cookies). The phone app needs its own token routes (section 8).

## 6. pastatrade101.com `#graphics`

- Title **"Design and motion that sell"**; the lead names the clients and links the YouTube channel.
- Tabs: All, then each kind with work, then **Motion & video** (video ads, then YouTube videos, then Shorts).
- One sliding row of tiles: designs 4:5 (logos contained), wide designs (a banner) on a double tile shown whole,
  YouTube videos 16:9, Shorts 9:16, all the same height. Captions are clamped to two lines on the tile.
- A tile's picture opens a viewer: the large photo (whole, never cropped), the video ad, or the YouTube video from youtube-nocookie.com, with a
  "Watch on YouTube" link.
- The build puts both lists into the page (readable without JavaScript); the browser refreshes them from
  `/api/work` and `/api/youtube`. A new upload shows within minutes; a new YouTube upload within about 30 minutes.
- The section is built to fit one screen from 1280 px wide (tile height `clamp(200px, 100svh - 510px, 460px)`).

## 7. Settings

| Setting | Default | What |
|---|---|---|
| `WHATSAPP_ASSISTANT_SAMPLES` | 3 | Samples sent after a pick |
| `WHATSAPP_ASSISTANT_VIDEOS` | off (production: on, 17 Dec) | Send videos too; Connect can since 17 Dec |
| `WHATSAPP_ASSISTANT_SAMPLES_PAUSE` | 5 | Seconds before the next question, so photos arrive first |
| `YOUTUBE_CHANNEL_ID` | the Pastatrade101 channel | Channel for `/api/youtube` |
| `YOUTUBE_CHANNEL_URL` | `https://www.youtube.com/@pastatrade101` | The channel link |
| `YOUTUBE_HIDE` | `JPLJbtx5Hss` | Video ids left out |

## 8. Phone app (Makutano Sites): proposed "Our work" tab

Not built. The app already signs in with `POST /api/auth/login` and sends `Authorization: Bearer <token>`
(`AppTokenAuth`, admins only, 401 signs the phone out), and reads `{ success, message, data }` /
`{ success: false, message, errors: [{ code, field?, message? }] }` (`App\Http\Api\Envelope`). The Our work tab
should follow the same pattern, reusing `WorkSamples` and the admin controller's rules:

| Proposed route (Bearer) | Body | Answer `data` |
|---|---|---|
| `GET /api/work/samples` | none | `{ groups: [{ key, title, note }], samples: [Sample], settings: { per_pick, videos, max_image, max_video, limits } }` |
| `POST /api/work/samples` | multipart `file`, `group`, `caption_en?`, `caption_sw?` | `{ sample: Sample }` (201); 422 `errors[].field = "file"` with the fix |
| `PATCH /api/work/samples/{id}` | JSON `{ action, group?, caption_en?, caption_sw? }` (actions as in section 5) | `{ sample: Sample }` |
| `DELETE /api/work/samples/{id}` | none | `{}` |
| `GET /api/work/samples/{id}/file?size=sm` | none | The file bytes (light copy for a photo) |
| `GET /api/youtube` | (public, exists) | as section 4 |

`Sample` = `id, group, kind, name, mime, bytes, size, caption_en, caption_sw, position, visible, last_error,
last_failed_at, created_at, link, thumb` (`thumb` = `/api/work/samples/{id}/file?size=sm` for a photo, else null).

App notes:
- Upload one file per request with progress (the server takes at most 24 MB per request); check type and size
  on the phone first (section 2) and show the server's 422 message as it is.
- Show `last_error` on a sample with a "Try again" (`retry`) button, as the web page does.
- Hiding stops the WhatsApp assistant sending it and removes it from pastatrade101.com within 5 minutes.
- Each sample the assistant sends costs one Connect credit; say so where the owner sets the count.
- Later: a YouTube tab that hides or shows a video needs `YOUTUBE_HIDE` moved from config into a setting the
  app can change (a small table or the settings store), plus `GET/PUT /api/youtube/hidden`.

## 9. Tests

`tests/Feature/WorkSamplesTest.php` (upload rules, files, web copies, `/api/work`, admin actions, assistant
sending and failures), `tests/Feature/YoutubeApiTest.php` (feeds, limits, cache, last good list, hide list,
no Shorts), `tests/Feature/WhatsAppAssistantTest.php` (captions and the more-work link). 236 tests pass.

## 10. Open

- Kiswahili captions and the assistant's motion/branding copy: Pastory to proofread.
- A real-phone test of the samples' order of arrival (spends Connect credits; ask first).
- Upload video samples (MP4 up to 16 MB, H.264 + AAC) to the motion kind: videos are on, but none is uploaded yet. Then a real-phone test of a video send (spends Connect credits; ask first).
- The phone app's Our work tab (section 8).
