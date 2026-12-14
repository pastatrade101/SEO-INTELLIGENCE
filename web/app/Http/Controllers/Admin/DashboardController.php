<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\DailyCheckCount;
use App\Models\QuoteRequest;
use App\Models\Scan;
use App\Services\AppSettings;
use App\Services\ScanTracker;
use App\Support\AdminRows;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/**
 * The admin overview: counts, the latest checks and quote requests, and the
 * public check's current settings. Days and weeks follow the report time zone.
 */
class DashboardController extends Controller
{
    public function __invoke(ScanTracker $tracker, AppSettings $settings): InertiaResponse
    {
        $tracker->refreshRunning();
        $zone = (string) config('seo.report.timezone');
        $weekStart = now($zone)->startOfWeek();
        $week = DailyCheckCount::query()->where('day', '>=', $weekStart->toDateString())->get();
        $today = $week->firstWhere('day', DailyCheckCount::today());

        return Inertia::render('Admin/Dashboard', [
            'stats' => [
                'today' => (int) $today?->started,
                'week' => (int) $week->sum('started'),
                'failed_week' => (int) $week->sum('failed'),
                'running' => Scan::query()->where('status', 'running')->count(),
                'kept' => Scan::query()->count(),
                'quotes_week' => QuoteRequest::query()->where('created_at', '>=', $weekStart->copy()->utc())->count(),
                'quotes_failed' => QuoteRequest::query()->where('delivery', 'failed')->count(),
            ],
            'counting_since' => DailyCheckCount::query()->min('day'),
            'checks' => AdminRows::checks(Scan::query()->latest()->orderByDesc('id')->limit(8)->get()),
            'quotes' => QuoteRequest::query()->with('scan')->latest()->orderByDesc('id')->limit(5)->get()->map(AdminRows::quote(...))->all(),
            'settings' => [
                'paused' => $settings->checksPaused(),
                'keep_hours' => $settings->keepHours(),
                'default_page_limit' => $settings->defaultPageLimit(),
                'max_page_limit' => $settings->maxPageLimit(),
            ],
        ]);
    }
}
