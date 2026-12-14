<?php

use App\Http\Controllers\Admin\CheckController;
use App\Http\Controllers\Admin\ClientController;
use App\Http\Controllers\Admin\DashboardController;
use App\Http\Controllers\Admin\IncidentController;
use App\Http\Controllers\Admin\PlanController;
use App\Http\Controllers\Admin\QuoteRequestController;
use App\Http\Controllers\Admin\SessionController;
use App\Http\Controllers\Admin\SettingsController;
use App\Http\Controllers\Admin\SiteController;
use App\Http\Middleware\AdminArea;
use App\Http\Middleware\EnsureAdmin;
use Illuminate\Support\Facades\Route;

/*
 * The private admin area, kept apart from the public check (routes/web.php).
 * Admins sign in with their Supabase Auth account; EnsureAdmin keeps every
 * other page here away from anyone else.
 *
 * Client Site Monitor (spec section 9): /admin/sites (status board),
 * /admin/clients, /admin/incidents and /admin/plans. Planned next:
 * /admin/renewals and /admin/reports (monthly client reports).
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

        Route::get('/settings', [SettingsController::class, 'edit'])->name('settings.edit');
        Route::put('/settings', [SettingsController::class, 'update'])->name('settings.update');

        Route::get('/sites', [SiteController::class, 'index'])->name('sites.index');
        Route::post('/sites', [SiteController::class, 'store'])->name('sites.store');
        Route::get('/sites/{site}', [SiteController::class, 'show'])->name('sites.show');
        Route::put('/sites/{site}', [SiteController::class, 'update'])->name('sites.update');
        Route::delete('/sites/{site}', [SiteController::class, 'destroy'])->name('sites.destroy');

        Route::get('/clients', [ClientController::class, 'index'])->name('clients.index');
        Route::put('/clients/{client}', [ClientController::class, 'update'])->name('clients.update');

        Route::get('/incidents', [IncidentController::class, 'index'])->name('incidents.index');
        Route::post('/incidents/{incident}/acknowledge', [IncidentController::class, 'acknowledge'])->whereUuid('incident')->name('incidents.acknowledge');
        Route::post('/incidents/{incident}/resolve', [IncidentController::class, 'resolve'])->whereUuid('incident')->name('incidents.resolve');

        Route::get('/plans', [PlanController::class, 'index'])->name('plans.index');
        Route::put('/plans/{plan}', [PlanController::class, 'update'])->name('plans.update');
    });
});
