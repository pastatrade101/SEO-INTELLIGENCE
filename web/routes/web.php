<?php

use App\Http\Controllers\QuoteController;
use App\Http\Controllers\ScanController;
use Illuminate\Support\Facades\Route;

Route::get('/', [ScanController::class, 'home'])->name('home');
Route::post('/scans', [ScanController::class, 'start'])->middleware('throttle:10,1')->name('scans.start');
Route::get('/scans/{scan}', [ScanController::class, 'show'])->name('scans.show');
Route::get('/scans/{scan}/status', [ScanController::class, 'status'])->name('scans.status');
Route::post('/scans/{scan}/cancel', [ScanController::class, 'cancel'])->name('scans.cancel');
Route::post('/scans/{scan}/again', [ScanController::class, 'again'])->middleware('throttle:10,1')->name('scans.again');
Route::get('/scans/{scan}/results', [ScanController::class, 'results'])->name('scans.results');
Route::get('/scans/{scan}/download/{format}', [ScanController::class, 'download'])->name('scans.download');
Route::post('/scans/{scan}/quote', [QuoteController::class, 'store'])->middleware('throttle:5,1')->name('scans.quote');
