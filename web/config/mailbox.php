<?php

/*
 * The mail module (Admin → Mail and the phone app). Not Laravel's own mail
 * settings (config/mail.php), which send the portal's e-mails.
 */
return [
    // 32 random bytes, base64 (`openssl rand -base64 32`), generated on the server and never shown.
    // It seals mailbox passwords. Without it no mailbox can be added or read.
    'secret_key' => env('MAILBOX_SECRET_KEY'),
    // The key before a change: still opens old passwords, which are then sealed again with the new key.
    'previous_key' => env('MAILBOX_SECRET_KEY_PREVIOUS'),

    // "off" stops reading mailboxes (the mail:sync command then does nothing).
    'sync' => env('MAILBOX_SYNC', 'on'),

    // Instant mail: an IMAP IDLE line to each inbox (`php artisan mail:idle`), so new mail is read and
    // pushed to the phone within seconds. off falls back to the scheduled read alone.
    'idle' => env('MAILBOX_IDLE', 'on') !== 'off',

    // Local development only: a mailbox whose server name ends in .fake-mail.test is answered by an
    // in-memory mailbox with sample mail, so every screen can be tried without a real mailbox.
    'dev_fake' => env('MAILBOX_DEV_FAKE', false),

    // Sending (step 2). "Undo send": a message waits this many seconds before it goes, so it can
    // still be taken back (the phone app sends at once). off stops sending: messages stay queued.
    'send' => env('MAILBOX_SEND', 'on') !== 'off',
    'undo_seconds' => (int) env('MAILBOX_UNDO_SECONDS', 10),

    // Minutes between reads of a connected mailbox, and how many messages one pass may bring in.
    'every_minutes' => (int) env('MAILBOX_SYNC_MINUTES', 2),
    'batch' => 40,
    'per_pass' => 400,

    // The phone app (Makutano Sites): sign-ins last this many days.
    'app_token_days' => (int) env('MAILBOX_APP_TOKEN_DAYS', 90),

    // Makutano Connect sends the phone's push notifications. Without a key, phones still read mail
    // but get no "New email" alerts.
    'connect' => [
        'url' => env('MAKUTANO_CONNECT_URL', 'https://connect.makutano.co.tz'),
        'key' => env('MAKUTANO_CONNECT_KEY'),
    ],

    // How the site names itself in the phone app.
    'site_name' => env('MAILBOX_SITE_NAME', 'Pastatrade101'),

    // Server presets for the mailbox form. Checked against the host's own documentation.
    'presets' => [
        'hostinger' => [
            'label' => 'Hostinger Email',
            'note' => 'The pastatrade101.com mailboxes are on Hostinger Email (the domain\'s MX records point to Hostinger). The username is the full email address.',
            'imap' => ['host' => 'imap.hostinger.com', 'port' => 993, 'security' => 'ssl'],
            'smtp' => ['host' => 'smtp.hostinger.com', 'port' => 465, 'security' => 'ssl'],
        ],
    ],
];
