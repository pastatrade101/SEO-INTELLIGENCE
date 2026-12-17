<?php

/*
 * The WhatsApp assistant (docs/whatsapp-assistant.md): a guided chat on the
 * Pastatrade101 WhatsApp number, by rules only (no AI). It asks one question
 * at a time with tap-to-choose buttons and lists, and ends with a request in
 * /admin/quotes and an alert to the owner.
 *
 * Every word the customer sees is below, in English and Kiswahili. WhatsApp's
 * limits (a test checks them): button 20 characters, list row title 24 and
 * description 72, list button 20, message 1024, footer 60.
 */
return [
    // Off until the owner switches it on, after the Connect webhook is set up.
    'on' => filter_var(env('WHATSAPP_ASSISTANT', false), FILTER_VALIDATE_BOOL),

    // Numbers the assistant never answers (comma-separated, 07… or 255…): staff, test phones.
    'ignore' => env('WHATSAPP_ASSISTANT_IGNORE', ''),

    // The signing secret of the portal's webhook in Connect, when it was made in Connect's
    // dashboard. `php artisan whatsapp:webhook --register` stores its own (encrypted) instead.
    'webhook_secret' => env('CONNECT_WEBHOOK_SECRET', ''),

    // One reminder this long after the assistant's last question, if the customer went quiet.
    'remind_after_minutes' => (int) env('WHATSAPP_ASSISTANT_REMIND_MINUTES', 120),

    // A chat with no reply for this long is closed as unfinished, and the owner is told while
    // WhatsApp's 24-hour reply window still has most of a day left.
    'abandon_after_hours' => 6,

    // A message Connect delivers later than this (after an outage) gets no automatic answer.
    'stale_minutes' => 60,

    // When Pastory usually answers, for "will reply within a few hours" or "on the next working day".
    'hours' => ['timezone' => 'Africa/Dar_es_Salaam', 'days' => [1, 2, 3, 4, 5, 6], 'from' => 8, 'to' => 20],

    // After a request is sent, or a person took over, the assistant stays quiet in that chat this long.
    'quiet_days' => 7,

    // A chat where the business wrote to the customer this recently is a person's chat: no assistant.
    'existing_chat_days' => 7,

    // Wrong answers in a row before the assistant hands the chat to a person.
    'max_retries' => 2,

    // Every message spends a Connect credit: a chat that reaches this many goes to a person.
    'max_messages' => 14,

    // The free SEO check from the chat: at most this many per number per day.
    'checks_per_day' => 2,

    // The work section of the portfolio's home page (it has no separate work page).
    'work_url' => 'https://pastatrade101.com/#work',
    // Under the last design sample: the site's Graphics & motion section, which shows the same uploads.
    'graphics_url' => 'https://pastatrade101.com/#graphics',

    // Work samples (admin › Assistant › Our work): photos of Pastory's designs, sent after a
    // customer picks a kind of design or asks to see examples. Each one is a WhatsApp message
    // (one Connect credit): never a whole group, at most this many at a time.
    'samples_per_pick' => (int) env('WHATSAPP_ASSISTANT_SAMPLES', 3),
    // Videos go out once Makutano Connect can send video messages; until then only photos do.
    'samples_videos' => filter_var(env('WHATSAPP_ASSISTANT_VIDEOS', false), FILTER_VALIDATE_BOOL),
    // WhatsApp downloads a photo before delivering it, so a question sent right after can arrive
    // first. The next message after samples waits this long after the last one.
    'samples_pause_seconds' => (int) env('WHATSAPP_ASSISTANT_SAMPLES_PAUSE', 5),

    // The services in the menu, in order, and the questions each one asks.
    'services' => [
        'website' => ['website_kind', 'timeline'],
        'seo' => ['site', 'seo_goal'],
        'app' => ['app_platform', 'timeline'],
        'branding' => ['brand_need', 'timeline'],
        'other' => ['details', 'timeline'],
    ],

    // How each question is answered: a list (up to 10 rows), buttons (up to 3) or typed text.
    'steps' => [
        'website_kind' => ['type' => 'list', 'answer' => 'kind', 'options' => ['business', 'shop', 'booking', 'personal', 'other']],
        'app_platform' => ['type' => 'buttons', 'answer' => 'platform', 'options' => ['android', 'iphone', 'both']],
        // The options are also the groups of work samples.
        'brand_need' => ['type' => 'list', 'answer' => 'need', 'options' => ['logo', 'flyers', 'social', 'motion', 'kit']],
        'seo_goal' => ['type' => 'buttons', 'answer' => 'goal', 'options' => ['traffic', 'speed', 'errors']],
        'timeline' => ['type' => 'buttons', 'answer' => 'timeline', 'options' => ['month', 'quarter', 'exploring']],
        'site' => ['type' => 'url', 'answer' => 'site'],
        'details' => ['type' => 'text', 'answer' => 'details'],
    ],

    // How soon they need it decides how warm the lead is.
    'score' => ['month' => 'hot', 'quarter' => 'warm', 'exploring' => 'cold'],

    // Words that work at any point, typed in either language. A single word counts when it is
    // the whole message ("menu"); a phrase of several words counts anywhere in the message.
    'keywords' => [
        'human' => ['person', 'human', 'agent', 'pastory', 'mtu', 'binadamu', 'talk to a person', 'speak to a person', 'real person',
            'talk to someone', 'call me', 'please call', 'ongea na mtu', 'kuongea na mtu', 'nipigie', 'mtu halisi'],
        'menu' => ['menu', 'start', 'restart', 'anza', 'mwanzo', 'anza upya', 'start again'],
        'stop' => ['stop', 'unsubscribe', 'acha', 'sitaki', 'stop messages'],
        'skip' => ['skip', 'ruka', 'none', 'no website', 'sina', 'sina tovuti'],
        'yes' => ['yes', 'send', 'ok', 'okay', 'ndiyo', 'ndio', 'tuma', 'sawa', 'yes send'],
        'change' => ['change', 'edit', 'badilisha', 'rekebisha'],
        'en' => ['english', 'kiingereza', 'in english'],
        'sw' => ['kiswahili', 'swahili', 'kwa kiswahili'],
    ],

    // A first message that names a service goes straight to it (looked for anywhere in the
    // message, whole words, first match in this order wins).
    'service_words' => [
        'seo' => ['seo', 'google', 'search engine', 'improve my website', 'boresha tovuti', 'website yangu', 'tovuti yangu'],
        'app' => ['app', 'apps', 'application', 'programu', 'android', 'iphone', 'mobile app'],
        // Not plain "design" or "video": "website design" or "a website with video" would land here.
        'branding' => ['logo', 'nembo', 'flyer', 'flyers', 'kipeperushi', 'vipeperushi', 'poster', 'posters', 'branding', 'brand',
            'graphics', 'graphic design', 'motion', 'motion graphics', 'animation', 'video ad', 'video ads', 'tangazo la video', 'matangazo'],
        'website' => ['website', 'web site', 'tovuti', 'webpage', 'web page', 'online shop', 'duka la mtandaoni'],
    ],

    // Prepared answers to common questions. When a customer asks one mid-chat (the words are
    // looked for inside their message), the answer goes out with the question they were on.
    // Pastory: check these say what you want before switching the assistant on.
    'faq' => [
        'price' => [
            'keywords' => ['price', 'prices', 'cost', 'how much', 'charges', 'bei', 'gharama', 'shilingi', 'tsh', 'kiasi gani'],
            'en' => 'Prices depend on what you need. Pastory sends you a clear quote once you send your request here.',
            'sw' => 'Bei inategemea unachohitaji. Pastory atakutumia bei kamili ukishatuma ombi lako hapa.',
        ],
        'time' => [
            'keywords' => ['how long', 'how many days', 'how many weeks', 'muda gani', 'itachukua', 'siku ngapi', 'wiki ngapi'],
            'en' => 'It depends on the size of the work. Pastory confirms the timeline together with the price.',
            'sw' => 'Inategemea ukubwa wa kazi. Pastory atathibitisha muda pamoja na bei.',
        ],
        'payment' => [
            'keywords' => ['how do i pay', 'payment', 'pay', 'malipo', 'nilipe', 'kulipa', 'lipa'],
            'en' => 'Pastory shares the payment details together with your quote.',
            'sw' => 'Pastory atakutumia maelekezo ya malipo pamoja na bei.',
        ],
        'work' => [
            'keywords' => ['portfolio', 'examples', 'your work', 'previous work', 'kazi zenu', 'kazi zako', 'mifano'],
            'en' => 'See our recent work here: https://pastatrade101.com/#work',
            'sw' => 'Tazama kazi zetu hapa: https://pastatrade101.com/#work',
        ],
    ],

    // Words that mark a first message as Kiswahili.
    'swahili_words' => ['habari', 'mambo', 'vipi', 'niaje', 'shikamoo', 'hujambo', 'nahitaji', 'naomba', 'nataka', 'bei', 'tovuti',
        'karibu', 'asante', 'sawa', 'ndiyo', 'hapana', 'je', 'naweza', 'gani', 'kiasi', 'mimi', 'yangu', 'kwa', 'na', 'ya', 'za'],

    'copy' => [
        'en' => [
            'welcome' => "Hi :name 👋 Welcome to *Pastatrade101*.\nWe build websites, apps and brands, and help businesses get found on Google.",
            'welcome_back' => 'Welcome back :name 👋',
            'menu_body' => 'What can we help you with?',
            'menu_button' => 'Choose',
            'menu_section' => 'Services',
            'menu_more' => 'Other options',
            'footer' => 'Type menu to start again · person for Pastory',
            'services' => [
                'website' => ['New website', 'Business site, online shop or bookings'],
                'seo' => ['Improve my website', 'Free SEO check, then fixes'],
                'app' => ['Mobile app', 'Android and iPhone apps'],
                'branding' => ['Graphics & motion design', 'Logos, flyers, social posts and video ads'],
                'other' => ['Something else', 'Tell us in your own words'],
            ],
            'human_row' => ['Talk to a person', 'Pastory replies here'],
            'language_row' => ['Kiswahili', 'Endelea kwa Kiswahili'],
            'pitch' => [
                'website' => 'We build fast, mobile-first websites that show up on Google, with WhatsApp and payments where you need them.',
                'seo' => 'Most websites lose customers to small problems: slow pages, missing titles, broken links. A free check shows what to fix.',
                'app' => 'We build Android and iPhone apps, from booking and ordering apps to tools for your team.',
                'branding' => 'A clear logo, consistent designs and eye-catching video ads make a business look established and trusted.',
                'other' => 'No problem.',
            ],
            'steps' => [
                'website_kind' => ['body' => 'What kind of website do you need?', 'button' => 'Choose', 'options' => [
                    'business' => ['Business / company', 'Show who you are and what you offer'],
                    'shop' => ['Online shop', 'Sell products and take payments'],
                    'booking' => ['Bookings / tours', 'Let customers book online'],
                    'personal' => ['Personal / portfolio', 'Your work and your services'],
                    'other' => ['Something else', 'You can explain later'],
                ]],
                'app_platform' => ['body' => 'Which phones should the app work on?', 'options' => [
                    'android' => 'Android', 'iphone' => 'iPhone', 'both' => 'Both',
                ]],
                'brand_need' => ['body' => 'What do you need?', 'button' => 'Choose', 'options' => [
                    'logo' => ['Logo', 'A new logo, or a better one'],
                    'flyers' => ['Flyers & posters', 'Designs to print or share'],
                    'social' => ['Social media designs', 'Posts for Instagram, Facebook, TikTok'],
                    'motion' => ['Motion & video ads', 'Animated adverts, intros and reels'],
                    'kit' => ['Full brand kit', 'Logo, colours, fonts and templates'],
                ]],
                'site' => ['body' => "Send me your website address, for example *example.co.tz*.\nI'll run a free SEO check on it right away.", 'skip' => 'No website yet'],
                'seo_goal' => [
                    'body' => "Your free check has started ✅\nThe report will be ready in a few minutes: :link\n\nWhat matters most to you?",
                    'body_no_check' => "Thanks! Pastory will look at :site personally.\n\nWhat matters most to you?",
                    'body_skipped' => 'No problem. What matters most to you?',
                    'options' => ['traffic' => 'More customers', 'speed' => 'A faster website', 'errors' => 'Fix errors'],
                ],
                'details' => ['body' => 'Tell me in a few words what you need.', 'too_short' => 'Please tell me a little more, in a few words.'],
                'timeline' => ['body' => 'When would you like to start?', 'options' => [
                    'month' => 'This month', 'quarter' => 'In 1–3 months', 'exploring' => 'Just exploring',
                ]],
                'name' => [
                    'body' => 'Last step: what name should Pastory use for you? Tap below or type it.',
                    'body_no_name' => 'Last step: what is your name? Add your business name too, if you have one.',
                    'bad' => 'Please type your name.',
                ],
                'confirm' => [
                    'body' => "Here is your request:\n\n:summary\n\nShall I send it to Pastory?",
                    'options' => ['send' => 'Send request', 'change' => 'Change something', 'human' => 'Talk to a person'],
                ],
                'change' => ['body' => 'What would you like to change?', 'button' => 'Choose', 'section' => 'Your answers'],
            ],
            'labels' => ['service' => 'Service', 'kind' => 'Type', 'platform' => 'Phones', 'need' => 'Need', 'site' => 'Website',
                'goal' => 'Goal', 'details' => 'Details', 'timeline' => 'Start', 'name' => 'Name'],
            'more_work' => 'More of our work: :work',
            'thanks' => "Thank you :name 🙏 Your request is with Pastory, who will reply here on WhatsApp :reply_time.\n\nMeanwhile, see our recent work: :work",
            'reply_soon' => 'usually within a few hours',
            'reply_later' => 'on the next working day, from 8 am',
            'followup' => 'Pastory has your request and will reply here soon 🙂',
            'handoff' => 'Sure 🙂 Pastory will reply to you here. You can write your question while you wait.',
            'media' => "Thanks! I've passed this to Pastory, who will reply here.",
            'retry' => 'Please tap one of the options 🙂',
            'bad_url' => "That doesn't look like a website address. Try again, for example *example.co.tz*, or type *skip*.",
            'stopped' => "Okay, I won't send more messages. Type *menu* any time to start again.",
            'remind' => 'Still there? 🙂 Tap an option to continue.',
        ],
        'sw' => [
            'welcome' => "Habari :name 👋 Karibu *Pastatrade101*.\nTunatengeneza tovuti, apps na nembo za biashara, na tunasaidia biashara zionekane Google.",
            'welcome_back' => 'Karibu tena :name 👋',
            'menu_body' => 'Tukusaidie nini leo?',
            'menu_button' => 'Chagua',
            'menu_section' => 'Huduma',
            'menu_more' => 'Mengineyo',
            'footer' => 'Andika menu kuanza upya · mtu kuongea na Pastory',
            'services' => [
                'website' => ['Tovuti mpya', 'Ya biashara, duka la mtandaoni au booking'],
                'seo' => ['Boresha tovuti yangu', 'Ukaguzi wa SEO bure, kisha marekebisho'],
                'app' => ['App ya simu', 'Android na iPhone'],
                'branding' => ['Graphics na video', 'Logo, vipeperushi, matangazo ya mitandao na video'],
                'other' => ['Kitu kingine', 'Eleza kwa maneno yako'],
            ],
            'human_row' => ['Ongea na mtu', 'Pastory atakujibu hapa'],
            'language_row' => ['English', 'Continue in English'],
            'pitch' => [
                'website' => 'Tunatengeneza tovuti za haraka, zinazofanya kazi vizuri kwenye simu na kuonekana Google, zenye WhatsApp na malipo pale unapohitaji.',
                'seo' => 'Tovuti nyingi hupoteza wateja kwa makosa madogo: kurasa nzito, vichwa vinavyokosekana, viungo vilivyovunjika. Ukaguzi wa bure unaonyesha cha kurekebisha.',
                'app' => 'Tunatengeneza apps za Android na iPhone, kuanzia za booking na oda hadi zana za timu yako.',
                'branding' => 'Logo nzuri, matangazo yanayofanana na video za matangazo zinazovutia huifanya biashara ionekane imara na ya kuaminika.',
                'other' => 'Sawa kabisa.',
            ],
            'steps' => [
                'website_kind' => ['body' => 'Unahitaji tovuti ya aina gani?', 'button' => 'Chagua', 'options' => [
                    'business' => ['Biashara / kampuni', 'Onyesha wewe ni nani na unatoa nini'],
                    'shop' => ['Duka la mtandaoni', 'Uza bidhaa na upokee malipo'],
                    'booking' => ['Booking / safari', 'Wateja waweke nafasi mtandaoni'],
                    'personal' => ['Binafsi / portfolio', 'Kazi zako na huduma zako'],
                    'other' => ['Nyingine', 'Utaeleza baadaye'],
                ]],
                'app_platform' => ['body' => 'App ifanye kazi kwenye simu gani?', 'options' => [
                    'android' => 'Android', 'iphone' => 'iPhone', 'both' => 'Zote mbili',
                ]],
                'brand_need' => ['body' => 'Unahitaji nini?', 'button' => 'Chagua', 'options' => [
                    'logo' => ['Logo', 'Logo mpya, au kuiboresha uliyonayo'],
                    'flyers' => ['Vipeperushi / posters', 'Matangazo ya kuchapisha au kusambaza'],
                    'social' => ['Picha za mitandao', 'Posti za Instagram, Facebook, TikTok'],
                    'motion' => ['Video za matangazo', 'Matangazo ya video, intro na reels'],
                    'kit' => ['Brand kit kamili', 'Logo, rangi, fonti na templates'],
                ]],
                'site' => ['body' => "Nitumie anwani ya tovuti yako, mfano *example.co.tz*.\nNitaikagua bure (SEO) sasa hivi.", 'skip' => 'Sina tovuti bado'],
                'seo_goal' => [
                    'body' => "Ukaguzi wako wa bure umeanza ✅\nRipoti itakuwa tayari baada ya dakika chache: :link\n\nNini ni muhimu zaidi kwako?",
                    'body_no_check' => "Asante! Pastory ataiangalia :site mwenyewe.\n\nNini ni muhimu zaidi kwako?",
                    'body_skipped' => 'Sawa. Nini ni muhimu zaidi kwako?',
                    'options' => ['traffic' => 'Wateja zaidi', 'speed' => 'Tovuti iwe haraka', 'errors' => 'Rekebisha makosa'],
                ],
                'details' => ['body' => 'Nieleze kwa maneno machache unachohitaji.', 'too_short' => 'Tafadhali nieleze kidogo zaidi, kwa maneno machache.'],
                'timeline' => ['body' => 'Ungependa kuanza lini?', 'options' => [
                    'month' => 'Mwezi huu', 'quarter' => 'Ndani ya miezi 1–3', 'exploring' => 'Naangalia tu',
                ]],
                'name' => [
                    'body' => 'Hatua ya mwisho: Pastory akuite jina gani? Bonyeza hapa chini au liandike.',
                    'body_no_name' => 'Hatua ya mwisho: jina lako ni nani? Ongeza na jina la biashara, kama unalo.',
                    'bad' => 'Tafadhali andika jina lako.',
                ],
                'confirm' => [
                    'body' => "Ombi lako ni hili:\n\n:summary\n\nNimtumie Pastory?",
                    'options' => ['send' => 'Tuma ombi', 'change' => 'Badilisha', 'human' => 'Ongea na mtu'],
                ],
                'change' => ['body' => 'Ungependa kubadilisha nini?', 'button' => 'Chagua', 'section' => 'Majibu yako'],
            ],
            'labels' => ['service' => 'Huduma', 'kind' => 'Aina', 'platform' => 'Simu', 'need' => 'Unahitaji', 'site' => 'Tovuti',
                'goal' => 'Lengo', 'details' => 'Maelezo', 'timeline' => 'Kuanza', 'name' => 'Jina'],
            'more_work' => 'Kazi zetu zaidi: :work',
            'thanks' => "Asante :name 🙏 Ombi lako limemfikia Pastory, atakujibu hapa WhatsApp :reply_time.\n\nKwa sasa, tazama kazi zetu: :work",
            'reply_soon' => 'mara nyingi ndani ya saa chache',
            'reply_later' => 'siku ya kazi inayofuata, kuanzia saa 2 asubuhi',
            'followup' => 'Pastory amepokea ombi lako na atakujibu hapa hivi karibuni 🙂',
            'handoff' => 'Sawa 🙂 Pastory atakujibu hapa. Unaweza kuandika swali lako wakati unasubiri.',
            'media' => 'Asante! Nimempa Pastory ujumbe wako, atakujibu hapa.',
            'retry' => 'Tafadhali bonyeza moja ya machaguo 🙂',
            'bad_url' => 'Hiyo haionekani kama anwani ya tovuti. Jaribu tena, mfano *example.co.tz*, au andika *ruka*.',
            'stopped' => 'Sawa, sitatuma ujumbe zaidi. Andika *menu* wakati wowote kuanza upya.',
            'remind' => 'Bado upo? 🙂 Bonyeza chaguo moja tuendelee.',
        ],
    ],
];
