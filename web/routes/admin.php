<?php

use App\Http\Controllers\Admin\CheckController;
use App\Http\Controllers\Admin\ClientController;
use App\Http\Controllers\Admin\DashboardController;
use App\Http\Controllers\Admin\FormMonitorController;
use App\Http\Controllers\Admin\IncidentController;
use App\Http\Controllers\Admin\MailAccountController;
use App\Http\Controllers\Admin\MailController;
use App\Http\Controllers\Admin\MailSendController;
use App\Http\Controllers\Admin\PlanController;
use App\Http\Controllers\Admin\QuoteRequestController;
use App\Http\Controllers\Admin\RenewalController;
use App\Http\Controllers\Admin\ReportController;
use App\Http\Controllers\Admin\ReviewController;
use App\Http\Controllers\Admin\SessionController;
use App\Http\Controllers\Admin\SettingsController;
use App\Http\Controllers\Admin\SiteController;
use App\Http\Controllers\Admin\WhatsAppAssistantController;
use App\Http\Controllers\Admin\WorkSampleController;
use App\Http\Middleware\AdminArea;
use App\Http\Middleware\EnsureAdmin;
use Illuminate\Support\Facades\Route;

/*
 * The private admin area, kept apart from the public check (routes/web.php).
 * Admins sign in with their Supabase Auth account; EnsureAdmin keeps every
 * other page here away from anyone else.
 *
 * Client Site Monitor (spec section 9): /admin/sites (status board),
 * /admin/clients, /admin/incidents, /admin/plans, /admin/renewals and
 * /admin/reports (monthly client reports).
 */
Route::prefix('admin')->name('admin.')->middleware(AdminArea::class)->group(function () {
    Route::get('/login', [SessionController::class, 'create'])->name('login');
    Route::post('/login', [SessionController::class, 'store'])->middleware('throttle:10,1')->name('login.store');

    Route::middleware(EnsureAdmin::class)->group(function () {
        Route::post('/logout', [SessionController::class, 'destroy'])->name('logout');
        Route::get('/', DashboardController::class)->name('dashboard');

        Route::get('/checks', [CheckController::class, 'index'])->name('checks.index');
        Route::post('/checks/{scan}/stop', [CheckController::class, 'stop'])->name('checks.stop');
        Route::delete('/checks/{scan}', [CheckController::class, 'destroy'])->name('checks.destroy');

        Route::get('/quotes', [QuoteRequestController::class, 'index'])->name('quotes.index');

        // The WhatsApp assistant's chats (docs/whatsapp-assistant.md).
        Route::get('/whatsapp', [WhatsAppAssistantController::class, 'index'])->name('whatsapp.index');
        Route::post('/whatsapp/{session}/release', [WhatsAppAssistantController::class, 'release'])->name('whatsapp.release');
        // The work samples it sends (photos and videos of Pastory's designs).
        Route::get('/whatsapp/work', [WorkSampleController::class, 'index'])->name('work.index');
        Route::post('/whatsapp/work', [WorkSampleController::class, 'store'])->middleware('throttle:120,10')->name('work.store');
        Route::patch('/whatsapp/work/{sample}', [WorkSampleController::class, 'update'])->name('work.update');
        Route::delete('/whatsapp/work/{sample}', [WorkSampleController::class, 'destroy'])->name('work.destroy');
        Route::get('/whatsapp/work/{sample}/file', [WorkSampleController::class, 'file'])->name('work.file');

        // Client reviews for pastatrade101.com (docs/reviews.md).
        Route::get('/reviews', [ReviewController::class, 'index'])->name('reviews.index');
        Route::post('/reviews', [ReviewController::class, 'store'])->name('reviews.store');
        Route::patch('/reviews/{review}', [ReviewController::class, 'update'])->name('reviews.update');
        Route::delete('/reviews/{review}', [ReviewController::class, 'destroy'])->name('reviews.destroy');

        // Mail (docs/mail-module.md): the inbox, then the mailboxes' settings.
        Route::get('/mail', [MailController::class, 'index'])->name('mail.index');
        Route::post('/mail/actions', [MailController::class, 'action'])->middleware('throttle:60,1')->name('mail.actions');
        Route::post('/mail/sync', [MailController::class, 'sync'])->middleware('throttle:20,10')->name('mail.sync');
        Route::patch('/mail/threads/{thread}', [MailController::class, 'update'])->name('mail.threads.update');
        Route::get('/mail/attachments/{attachment}', [MailController::class, 'attachment'])->middleware('throttle:60,1')->name('mail.attachments.show');
        // Writing, replying and forwarding (JSON, for the composer).
        Route::post('/mail/send', [MailSendController::class, 'send'])->middleware('throttle:30,5')->name('mail.send');
        Route::post('/mail/drafts', [MailSendController::class, 'draft'])->middleware('throttle:120,5')->name('mail.drafts.store');
        Route::delete('/mail/drafts/{outbox}', [MailSendController::class, 'discard'])->name('mail.drafts.destroy');
        Route::post('/mail/uploads', [MailSendController::class, 'upload'])->middleware('throttle:60,10')->name('mail.uploads');
        Route::get('/mail/contacts', [MailSendController::class, 'contacts'])->middleware('throttle:120,1')->name('mail.contacts');
        Route::get('/mail/outbox', [MailSendController::class, 'outbox'])->name('mail.outbox');
        Route::post('/mail/outbox/{outbox}/undo', [MailSendController::class, 'undo'])->name('mail.outbox.undo');
        Route::post('/mail/outbox/{outbox}/retry', [MailSendController::class, 'retry'])->middleware('throttle:30,5')->name('mail.outbox.retry');
        Route::post('/mail/outbox/{outbox}/cancel', [MailSendController::class, 'cancel'])->name('mail.outbox.cancel');
        Route::get('/mail/accounts', [MailAccountController::class, 'index'])->name('mail.accounts.index');
        Route::post('/mail/accounts', [MailAccountController::class, 'store'])->middleware('throttle:10,1')->name('mail.accounts.store');
        Route::post('/mail/accounts/test', [MailAccountController::class, 'test'])->middleware('throttle:10,1')->name('mail.accounts.test');
        Route::put('/mail/accounts/{account}', [MailAccountController::class, 'update'])->middleware('throttle:10,1')->name('mail.accounts.update');
        Route::post('/mail/accounts/{account}/sync', [MailAccountController::class, 'sync'])->middleware('throttle:20,10')->name('mail.accounts.sync');
        Route::post('/mail/accounts/{account}/pause', [MailAccountController::class, 'pause'])->name('mail.accounts.pause');
        Route::post('/mail/accounts/{account}/default', [MailAccountController::class, 'makeDefault'])->name('mail.accounts.default');
        Route::delete('/mail/accounts/{account}', [MailAccountController::class, 'destroy'])->name('mail.accounts.destroy');

        Route::get('/settings', [SettingsController::class, 'edit'])->name('settings.edit');
        Route::put('/settings', [SettingsController::class, 'update'])->name('settings.update');

        Route::get('/sites', [SiteController::class, 'index'])->name('sites.index');
        Route::post('/sites', [SiteController::class, 'store'])->name('sites.store');
        Route::get('/sites/{site}', [SiteController::class, 'show'])->name('sites.show');
        Route::put('/sites/{site}', [SiteController::class, 'update'])->name('sites.update');
        Route::delete('/sites/{site}', [SiteController::class, 'destroy'])->name('sites.destroy');
        Route::get('/sites/{site}/forms/scan', [FormMonitorController::class, 'scan'])->middleware('throttle:10,1')->name('sites.forms.scan');
        Route::post('/sites/{site}/forms', [FormMonitorController::class, 'store'])->name('sites.forms.store');
        Route::post('/sites/{site}/forms/tests', [FormMonitorController::class, 'storeTest'])->name('sites.forms.tests.store');
        Route::delete('/sites/{site}/forms/{monitor}', [FormMonitorController::class, 'destroy'])->whereUuid('monitor')->name('sites.forms.destroy');

        Route::get('/clients', [ClientController::class, 'index'])->name('clients.index');
        Route::put('/clients/{client}', [ClientController::class, 'update'])->name('clients.update');

        Route::get('/incidents', [IncidentController::class, 'index'])->name('incidents.index');
        Route::post('/incidents/{incident}/acknowledge', [IncidentController::class, 'acknowledge'])->whereUuid('incident')->name('incidents.acknowledge');
        Route::post('/incidents/{incident}/resolve', [IncidentController::class, 'resolve'])->whereUuid('incident')->name('incidents.resolve');

        Route::get('/plans', [PlanController::class, 'index'])->name('plans.index');
        Route::put('/plans/{plan}', [PlanController::class, 'update'])->name('plans.update');
        Route::get('/renewals', [RenewalController::class, 'index'])->name('renewals.index');
        Route::post('/renewals', [RenewalController::class, 'store'])->name('renewals.store');
        Route::post('/renewals/refresh', [RenewalController::class, 'refresh'])->middleware('throttle:6,1')->name('renewals.refresh');
        Route::put('/renewals/{renewal}', [RenewalController::class, 'update'])->name('renewals.update');
        Route::post('/renewals/{renewal}/renewed', [RenewalController::class, 'renewed'])->name('renewals.renewed');
        Route::delete('/renewals/{renewal}', [RenewalController::class, 'destroy'])->name('renewals.destroy');
        Route::get('/reports', [ReportController::class, 'index'])->name('reports.index');
        Route::post('/reports', [ReportController::class, 'store'])->name('reports.store');
        Route::get('/reports/{report}', [ReportController::class, 'show'])->name('reports.show');
        Route::get('/reports/{report}/preview', [ReportController::class, 'preview'])->name('reports.preview');
        Route::get('/reports/{report}/pdf', [ReportController::class, 'pdf'])->name('reports.pdf');
        Route::put('/reports/{report}', [ReportController::class, 'update'])->name('reports.update');
        Route::post('/reports/{report}/rebuild', [ReportController::class, 'rebuild'])->name('reports.rebuild');
        Route::post('/reports/{report}/send', [ReportController::class, 'send'])->middleware('throttle:10,1')->name('reports.send');
        Route::delete('/reports/{report}', [ReportController::class, 'destroy'])->name('reports.destroy');
    });
});
