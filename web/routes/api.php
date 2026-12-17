<?php

use App\Http\Controllers\Api\CheckApiController;
use App\Http\Controllers\Api\ConnectWebhookController;
use App\Http\Controllers\Api\MailApiController;
use App\Http\Controllers\Api\ReviewApiController;
use App\Http\Controllers\Api\SiteAppController;
use App\Http\Controllers\Api\WhatsAppApiController;
use App\Http\Controllers\Api\WorkApiController;
use App\Http\Controllers\Api\YoutubeApiController;
use App\Http\Middleware\AppTokenAuth;
use Illuminate\Support\Facades\Route;

/*
 * The Makutano Sites phone app (https://seo.pastatrade101.com/api/...). The
 * engine keeps /api/v1/*; the web container's Caddy sends every other /api
 * path here. Bearer tokens only, no cookies; answers in the app's envelope
 * (App\Http\Api\Envelope). Mail (docs/mail-module.md), the public
 * page's checks (docs/check-alerts.md), WhatsApp chats (docs/whatsapp.md)
 * and, public, client reviews (docs/reviews.md) and Connect's signed webhook
 * for the WhatsApp assistant (docs/whatsapp-assistant.md).
 */
Route::get('/health', [SiteAppController::class, 'health'])->middleware('throttle:60,1');
Route::get('/branding', [SiteAppController::class, 'branding'])->middleware('throttle:60,1');
Route::post('/auth/login', [SiteAppController::class, 'login'])->middleware('throttle:10,1');
Route::delete('/devices', [SiteAppController::class, 'removeDevice'])->middleware('throttle:20,1');

// Makutano Connect's events for the WhatsApp assistant (docs/whatsapp-assistant.md): signed, no sign-in.
Route::post('/connect/events', ConnectWebhookController::class)->middleware('throttle:600,1')->name('connect.webhook');

// Client reviews for pastatrade101.com (docs/reviews.md): public, no sign-in.
Route::get('/reviews', [ReviewApiController::class, 'index'])->middleware('throttle:120,1');
Route::get('/reviews/invite/{code}', [ReviewApiController::class, 'invite'])->middleware('throttle:30,1');
Route::post('/reviews/invite/{code}', [ReviewApiController::class, 'submit'])->middleware('throttle:10,1');

// The work samples pastatrade101.com shows (docs/whatsapp-assistant.md): public, no sign-in.
Route::get('/work', [WorkApiController::class, 'index'])->middleware('throttle:120,1');
// the owner's latest YouTube Shorts and videos, for the same section (no sign-in)
Route::get('/youtube', [YoutubeApiController::class, 'index'])->middleware('throttle:120,1');

Route::middleware([AppTokenAuth::class, 'throttle:120,1'])->group(function () {
    Route::get('/auth/me', [SiteAppController::class, 'me']);
    Route::post('/auth/logout', [SiteAppController::class, 'logout']);
    Route::post('/devices', [SiteAppController::class, 'registerDevice'])->middleware('throttle:20,1');

    Route::get('/checks', [CheckApiController::class, 'index']);
    Route::get('/checks/{check}', [CheckApiController::class, 'show']);

    // The WhatsApp inbox, through Makutano Connect (docs/whatsapp.md).
    Route::prefix('whatsapp')->group(function () {
        Route::get('/connection', [WhatsAppApiController::class, 'connection']);
        Route::post('/connection/test', [WhatsAppApiController::class, 'test'])->middleware('throttle:10,1');
        Route::get('/conversations', [WhatsAppApiController::class, 'conversations']);
        Route::get('/conversations/{id}', [WhatsAppApiController::class, 'conversation']);
        Route::post('/conversations/{id}/read', [WhatsAppApiController::class, 'read']);
        // A chat message's photo or file (the `url` in its `media`), fetched from Connect.
        Route::get('/messages/{id}/media', [WhatsAppApiController::class, 'media'])->name('app.whatsapp.media');
        Route::patch('/conversations/{id}', [WhatsAppApiController::class, 'inConnect']);
        Route::put('/conversations/{id}', [WhatsAppApiController::class, 'inConnect']);
        Route::post('/conversations/{id}/notes', [WhatsAppApiController::class, 'inConnect']);
        Route::get('/templates', [WhatsAppApiController::class, 'templates']);
        Route::get('/templates/manage', [WhatsAppApiController::class, 'inConnect']);
        Route::post('/templates/check', [WhatsAppApiController::class, 'inConnect']);
        Route::post('/templates', [WhatsAppApiController::class, 'inConnect']);
        Route::post('/send', [WhatsAppApiController::class, 'send'])->middleware('throttle:30,1');
    });

    Route::prefix('mail')->group(function () {
        Route::get('/overview', [MailApiController::class, 'overview']);
        Route::post('/accounts/{account}/sync', [MailApiController::class, 'sync'])->middleware('throttle:20,10');
        Route::get('/threads', [MailApiController::class, 'threads']);
        Route::get('/threads/{thread}', [MailApiController::class, 'thread']);
        Route::patch('/threads/{thread}', [MailApiController::class, 'updateThread']);
        Route::post('/actions', [MailApiController::class, 'actions'])->middleware('throttle:60,1');
        Route::get('/attachments/{attachment}', [MailApiController::class, 'attachment'])->middleware('throttle:60,1');
        Route::get('/contacts', [MailApiController::class, 'contacts']);
        Route::get('/outbox', [MailApiController::class, 'outbox']);
        Route::post('/outbox/{id}/retry', [MailApiController::class, 'retry'])->middleware('throttle:30,5');
        Route::post('/outbox/{id}/cancel', [MailApiController::class, 'cancel']);
        Route::post('/uploads', [MailApiController::class, 'upload'])->middleware('throttle:60,10');
        Route::post('/send', [MailApiController::class, 'send'])->middleware('throttle:30,5');
        Route::post('/drafts', [MailApiController::class, 'saveDraft'])->middleware('throttle:120,5');
        Route::delete('/drafts/{id}', [MailApiController::class, 'discardDraft']);
        Route::get('/assignees', [MailApiController::class, 'assignees']);
        Route::get('/templates', [MailApiController::class, 'templates']);
        Route::post('/templates/{id}/render', [MailApiController::class, 'renderTemplate']);
    });
});
