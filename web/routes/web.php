<?php

use App\Http\Controllers\QuoteController;
use App\Http\Controllers\ScanController;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Str;

Route::get('/', [ScanController::class, 'home'])->name('home');
Route::post('/scans', [ScanController::class, 'start'])->middleware('throttle:10,1')->name('scans.start');

// Checks are deleted seo.keep_hours after they finish (seo:prune). An old
// link goes back to the start page, which says why and drops the check from
// the visitor's recent list.
$gone = function (Request $request) {
    if ($request->expectsJson()) {
        return response()->json(['message' => 'This check has been deleted.'], 404);
    }
    $id = (string) $request->route('scan');

    return redirect()->route('home')->with('expired', Str::isUlid($id) ? strtolower($id) : true);
};

Route::get('/scans/{scan}', [ScanController::class, 'show'])->name('scans.show')->missing($gone);
Route::get('/scans/{scan}/status', [ScanController::class, 'status'])->name('scans.status')->missing($gone);
Route::post('/scans/{scan}/cancel', [ScanController::class, 'cancel'])->name('scans.cancel')->missing($gone);
Route::post('/scans/{scan}/again', [ScanController::class, 'again'])->middleware('throttle:10,1')->name('scans.again')->missing($gone);
Route::get('/scans/{scan}/results', [ScanController::class, 'results'])->name('scans.results')->missing($gone);
Route::get('/scans/{scan}/download/{format}', [ScanController::class, 'download'])->name('scans.download')->missing($gone);
Route::post('/scans/{scan}/quote', [QuoteController::class, 'store'])->middleware('throttle:5,1')->name('scans.quote')->missing($gone);
