<?php

use App\Http\Controllers\QuoteController;
use App\Http\Controllers\ScanController;
use App\Http\Controllers\WorkSampleFileController;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Str;

Route::get('/', [ScanController::class, 'home'])->name('home');
Route::post('/scans', [ScanController::class, 'start'])->middleware('throttle:10,1')->name('scans.start');

// Checks are deleted the keep time after they finish (seo:prune). An old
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

// Work samples the WhatsApp assistant sends (docs/whatsapp-assistant.md): WhatsApp fetches each
// file from here when it sends it. No session or cookies: the answer is the file alone.
Route::get('/media/work/{file}', WorkSampleFileController::class)
    ->where('file', '[0-9]{1,18}-[0-9a-f]{16}(\.(jpg|png|mp4)|-(sm|lg)\.webp)')
    ->withoutMiddleware('web')->middleware('throttle:240,1')->name('work.file');
