# Client reviews

Clients write a review of the work through a link made for them; it shows on the
pastatrade101.com home page (`#reviews`, "What clients say") once the admin publishes it.

## Flow

1. **Admin → Portfolio → Reviews → New review link.** The client's name, company and
   (optional) what was built for them. Their email and the note are private. The portal
   makes an 8-character code (no 0/O/1/I/L) and opens a popup to send
   `https://pastatrade101.com/review/<code>`: Copy, WhatsApp or Email, in English or Kiswahili.
2. **The client opens the link.** The page (`review/index.html` in the portfolio, built by
   `tools/build.mjs`, script `assets/review.js`) greets them by name, in English or Kiswahili
   (they switch at the top; a phone set to Swahili starts in Kiswahili). Stars 1–5, the review
   (60–280 characters, about two or three sentences, so the home page cards stay one size), the name and company to show, and consent. The review is stored in the
   language the page was in. A hidden field catches bots.
3. **The owner is told.** "New review: Neema J. ★★★★★" goes to `seo.contact.email`
   (info@) through Resend, the quote form's account, so it reaches the phone like any mail.
   The menu shows a count of reviews waiting.
4. **Publish or Hide.** Until it is published the client can reopen the link and change it.
   Published or hidden, the link only says thank you. Edit can fix the name, company or language
   shown. Delete removes the link and the review.
5. **The home page.** `tools/build.mjs` bakes the published reviews in (from
   `REVIEWS_URL`, default `https://seo.pastatrade101.com/api/reviews`), and `assets/reviews.js`
   refreshes them from `/review-api/` in the browser, so a newly published review shows within
   about five minutes (`Cache-Control: max-age=300`) without a rebuild. No reviews: the section is hidden.

## Portal API (public, no sign-in)

| | | |
|---|---|---|
| `GET /api/reviews` | published reviews, newest first (24), `count`, `average` | 120/min |
| `GET /api/reviews/invite/{code}` | who the link is for, `state` open/submitted/closed, the review once sent | 30/min |
| `POST /api/reviews/invite/{code}` | `name, company, rating, text, language (en/sw), consent, website (honeypot)` | 10/min |

Never in any public answer: the code list, the client's email, the private note.

## pastatrade101.com (shared Caddy)

The pastatrade101.com block needs two handlers, **before** `handle /api*` (that path is
another app's):

```caddy
	# client reviews: the SEO Check portal's public review API (docs/reviews.md in SEO-INTELLIGENCE)
	handle_path /review-api/* {
		rewrite * /api/reviews{path}
		reverse_proxy <seo web container>:<port> {
			header_up Host seo.pastatrade101.com
		}
	}
	# one review page for every client's code
	@reviewpage path_regexp reviewpage ^/review/[A-Za-z0-9]{6,12}/?$
	handle @reviewpage {
		rewrite * /review/index.html
		reverse_proxy portfolio:80
	}
```

The review page carries `noindex`, has no canonical and is not in the sitemap.

## Settings

`SEO_REVIEW_LINK_BASE` (default `https://pastatrade101.com/review/`): where review links point.
