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

    // Page limits offered on the form; the first is the default.
    'page_limits' => [500, 100, 2000, 5000],

    // Seconds between progress checks on the progress page.
    'poll_seconds' => 1.5,
];
