<?php

use App\Http\Controllers\Admin\CheckController;
use App\Http\Controllers\Admin\DashboardController;
use App\Http\Controllers\Admin\QuoteRequestController;
use App\Http\Controllers\Admin\SessionController;
use App\Http\Controllers\Admin\SettingsController;
use App\Http\Middleware\AdminArea;
use App\Http\Middleware\EnsureAdmin;
use Illuminate\Support\Facades\Route;

/*
 * The private admin area, kept apart from the public check (routes/web.php).
 * Admins sign in with their Supabase Auth account; EnsureAdmin keeps every
 * other page here away from anyone else.
 *
 * Planned next (Client Site Monitor spec, section 9), not built yet:
 * /admin/sites (status board), /admin/clients, /admin/incidents,
 * /admin/renewals, /admin/reports (monthly client reports), /admin/plans.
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
    });
});
