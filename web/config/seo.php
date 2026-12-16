<?php

// Connection to the Rust SEO engine (apps/api in this repository). Laravel
// signs in with one service account and runs every scan through it.

return [
    // Base URL of seo-api, without /api/v1.
    'api_url' => env('SEO_API_URL', 'http://127.0.0.1:8080'),

    // Service account on the engine (an org member allowed to manage projects).
    'email' => env('SEO_API_EMAIL'),
    'password' => env('SEO_API_PASSWORD'),

    // Optional: pin the organization and project new websites go into.
    // Empty means the first organization and its first active project.
    'org_id' => env('SEO_ORG_ID'),
    'project_id' => env('SEO_PROJECT_ID'),

    // Pages fetched at the same time from the checked site (1-16). The
    // engine's delay between requests is shared between them, so 4 parallel
    // requests with the default 500 ms delay start one every 125 ms. A site
    // that starts failing is slowed down automatically.
    'parallel_requests' => (int) env('SEO_PARALLEL_REQUESTS', 4),

    // Longest one scan may run, in minutes (1-1440). When it runs out the
    // scan stops and the report covers the pages checked so far.
    'max_crawl_minutes' => (int) env('SEO_MAX_CRAWL_MINUTES', 60),

    // Hours a finished check is kept. After that the check, its report and
    // everything the engine stored for the site are deleted by
    // `php artisan seo:prune` (hourly in the web container). 0 keeps them.
    'keep_hours' => (int) env('SEO_KEEP_HOURS', 24),

    // The check log: for each check, the site address, what the visitor said
    // brings them and how it ended; never the report. It outlives the check
    // for the owner's phone app, and seo:prune deletes entries older than this.
    'check_log_months' => (int) env('SEO_CHECK_LOG_MONTHS', 12),

    // "New check" on the owner's phone (Makutano Sites, through Makutano
    // Connect). Connect knows the topics enquiries/quotes/chats/mail and the
    // targets lead/quote/chat/mail_thread/mail_inbox; a check goes out as an
    // enquiry until Connect and the app learn a topic of its own.
    'check_alerts' => [
        'on' => (bool) env('SEO_CHECK_ALERTS', true),
        'topic' => env('SEO_CHECK_ALERT_TOPIC', 'enquiries'),
        'target' => env('SEO_CHECK_ALERT_TARGET', 'lead'),
    ],

    // The PDF download: times are printed in this time zone (an IANA name
    // such as Africa/Dar_es_Salaam), and the header and footer carry this
    // name, link and accent colour.
    'report' => [
        'timezone' => env('SEO_REPORT_TIMEZONE', 'Africa/Dar_es_Salaam'),
        'brand_name' => env('SEO_REPORT_BRAND_NAME', 'Pastory Joseph'),
        'brand_url' => env('SEO_REPORT_BRAND_URL', 'https://pastatrade101.com'),
        'brand_accent' => env('SEO_REPORT_BRAND_ACCENT', '#f7931a'),
    ],

    // Page limits offered on the form; the first is the default.
    'page_limits' => [500, 100, 2000, 5000],

    // Seconds between progress checks on the progress page.
    'poll_seconds' => 1.5,

    // Who fixes the problems the report finds. Quote requests from the
    // results page are e-mailed to this address through Resend (see
    // 'quote' below); the WhatsApp number adds a "Chat on WhatsApp" button
    // with the site and its issues filled in.
    'contact' => [
        'name' => env('SEO_CONTACT_NAME', ''),
        'email' => env('SEO_CONTACT_EMAIL', ''),
        // International format, digits only or with + and spaces: +255 7XX XXX XXX
        'whatsapp' => env('SEO_CONTACT_WHATSAPP', ''),
        // The business WhatsApp number (Makutano Connect), where the WhatsApp assistant answers
        // (docs/whatsapp-assistant.md). Set, it adds a floating "Chat on WhatsApp" button to the
        // public pages, with a first message ready to send. International format.
        'chat' => env('SEO_CHAT_WHATSAPP', ''),
        'chat_text' => 'Hello Pastatrade101, I need help with my website SEO.',
    ],

    // Quote request e-mails. They go out through Resend's API with the key
    // in RESEND_API_KEY (config/services.php). The from address must be on a
    // domain verified in Resend. Requests are always saved in the
    // quote_requests table, even when e-mail is not set up yet.
    'quote' => [
        'from' => env('SEO_QUOTE_FROM', ''),
        // Send the person a short copy of their request.
        'send_copy' => (bool) env('SEO_QUOTE_SEND_COPY', true),
        // Shown after sending and in the copy, e.g. "within 24 hours". Empty = no promise.
        'reply_time' => env('SEO_QUOTE_REPLY_TIME', ''),
    ],

    // Client reviews for pastatrade101.com (/admin/reviews, docs/reviews.md):
    // each client gets their own link; a review shows on the portfolio's home
    // page once the admin publishes it. The link opens the portfolio's review
    // page, which the shared Caddy serves for /review/<code>.
    'reviews' => [
        'link_base' => env('SEO_REVIEW_LINK_BASE', 'https://pastatrade101.com/review/'),
        // Reviews the portfolio's home page gets, newest first.
        'public_limit' => 24,
    ],

    // Client Site Monitor (/admin/sites). Client sites live in their own
    // engine organization, so the public check and seo:prune never touch
    // them. Alerts go to the admin only, by e-mail through the engine's SMTP
    // (SEO_SMTP_URL on the engine).
    'monitor' => [
        'org_slug' => env('SEO_MONITOR_ORG_SLUG', 'maintenance-clients'),
        'org_name' => env('SEO_MONITOR_ORG_NAME', 'Maintenance clients'),
        'alert_email' => env('SEO_MONITOR_ALERT_EMAIL', ''),
        // Seconds between checks for the other monitors of a site; the home
        // page interval comes from the site's plan.
        'intervals' => [
            'ssl' => 43200,
            'dns' => 3600,
            'robots' => 21600,
            'sitemap' => 86400,
        ],
        // Form checks run once a day from this local time, spread over a few
        // minutes so sites on one server are not all loaded at once.
        'form_check_at' => '06:00',
        'form_spread_minutes' => 10,
        // Weekly test messages (clients who agreed in writing): the day and
        // local time the first one goes out, then every week at that slot.
        'form_test_day' => 'tuesday',
        'form_test_at' => '10:00',
        // Seconds the status board keeps engine answers.
        'board_cache_seconds' => 60,
        // Where the checking server is, for the report's small print ("in Germany"). Empty: not said.
        'location' => env('SEO_MONITOR_LOCATION', ''),
        // Days, renewal reminders, report periods and send times follow this zone.
        'timezone' => env('SEO_MONITOR_TIMEZONE', 'Africa/Dar_es_Salaam'),
        // Renewal reminders go out from this local hour (monitor:run runs hourly).
        'reminder_hour' => 8,
        // On the 1st, monthly reports start from this local hour.
        'report_hour' => 2,
        // Pages crawled for each client site's monthly SEO Health score.
        'report_max_pages' => (int) env('SEO_MONITOR_REPORT_MAX_PAGES', 500),
        // A crawl that ended this many days before is reused instead of a new one.
        'report_reuse_crawl_days' => 3,
        // Hours a report waits for its crawl before it is built without a fresh score.
        'report_crawl_wait_hours' => 8,
    ],
];
