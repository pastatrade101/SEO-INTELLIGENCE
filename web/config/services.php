<?php

return [

    /*
    |--------------------------------------------------------------------------
    | Third Party Services
    |--------------------------------------------------------------------------
    |
    | This file is for storing the credentials for third party services such
    | as Resend, Postmark, AWS, and more. This file provides the de facto
    | location for this type of information, allowing packages to have
    | a conventional file to locate the various service credentials.
    |
    */

    'postmark' => [
        'key' => env('POSTMARK_API_KEY'),
    ],

    'resend' => [
        'key' => env('RESEND_API_KEY'),
    ],

    // Admin sign-in (/admin) goes through Supabase Auth on the self-hosted
    // Supabase: its API address (https://supabase.example.com, or the Kong
    // container inside Docker) and its publishable key (Studio: Settings →
    // API Keys, "sb_publishable_…"; older set-ups call it the anon key).
    // Never the secret key. Only Supabase users marked with
    // `php artisan admin:grant` may open /admin.
    'supabase' => [
        'url' => env('SUPABASE_URL'),
        'key' => env('SUPABASE_PUBLISHABLE_KEY', env('SUPABASE_ANON_KEY')),
    ],

    'ses' => [
        'key' => env('AWS_ACCESS_KEY_ID'),
        'secret' => env('AWS_SECRET_ACCESS_KEY'),
        'region' => env('AWS_DEFAULT_REGION', 'us-east-1'),
    ],

    // the owner's YouTube channel: pastatrade101.com shows its latest Shorts and videos (GET /api/youtube)
    'youtube' => [
        'channel_id' => env('YOUTUBE_CHANNEL_ID', 'UCmXEWY4dqltZL9DssAt-VWA'),
        'url' => env('YOUTUBE_CHANNEL_URL', 'https://www.youtube.com/@pastatrade101'),
        'shorts' => 8,
        'videos' => 4,
        // videos the site leaves out (ids, comma-separated in YOUTUBE_HIDE)
        'hide' => array_values(array_filter(array_map('trim', explode(',', (string) env('YOUTUBE_HIDE', 'JPLJbtx5Hss'))))),
    ],

    'slack' => [
        'notifications' => [
            'bot_user_oauth_token' => env('SLACK_BOT_USER_OAUTH_TOKEN'),
            'channel' => env('SLACK_BOT_USER_DEFAULT_CHANNEL'),
        ],
    ],

];
