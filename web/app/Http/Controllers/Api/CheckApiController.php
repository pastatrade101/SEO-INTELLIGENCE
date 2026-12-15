<?php

namespace App\Http\Controllers\Api;

use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use App\Models\CheckLog;
use App\Models\Scan;
use App\Services\EngineException;
use App\Services\ScanTracker;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

/**
 * The checks people start on the public page, for the owner's phone app:
 * site address, what brings them, how it ended, and the report while it is
 * kept. Newest first, in the app's page shape { items, pagination }.
 */
class CheckApiController extends Controller
{
    public function index(Request $request, ScanTracker $tracker): JsonResponse
    {
        // A visitor may leave before their check ends: ask the engine about
        // the checks still running, as the admin Checks page does. The scan's
        // update copies the end into the log.
        $tracker->refreshRunning();
        $v = $request->validate([
            'q' => ['nullable', 'string', 'max:200'],
            'intent' => ['nullable', Rule::in(array_keys(CheckLog::INTENTS))],
            'page' => ['nullable', 'integer', 'min:1', 'max:10000'],
            'limit' => ['nullable', 'integer', 'min:1', 'max:100'],
        ]);
        $search = strtolower(str_replace(['%', '_', '\\'], '', trim((string) ($v['q'] ?? ''))));
        $page = CheckLog::query()
            ->when($search !== '', fn ($q) => $q->whereLike('host', "%$search%"))
            ->when($v['intent'] ?? null, fn ($q, $intent) => $q->where('intent', $intent))
            ->latest()
            ->orderByDesc('id')
            ->paginate((int) ($v['limit'] ?? 30), ['*'], 'page', (int) ($v['page'] ?? 1));
        $kept = Scan::query()->whereIn('id', $page->getCollection()->pluck('scan_id')->filter()->all())->get()->keyBy('id');

        return Envelope::ok([
            'items' => $page->getCollection()->map(fn (CheckLog $log) => self::row($log, $kept[$log->scan_id] ?? null))->values()->all(),
            'pagination' => ['page' => $page->currentPage(), 'totalPages' => max(1, $page->lastPage()), 'total' => $page->total()],
            'counts' => [
                'today' => CheckLog::query()->where('created_at', '>=', now()->startOfDay())->count(),
                'week' => CheckLog::query()->where('created_at', '>=', now()->subDays(7))->count(),
            ],
            'intents' => collect(CheckLog::INTENTS)->map(fn ($label, $key) => ['key' => $key, 'label' => $label])->values()->all(),
        ]);
    }

    public function show(string $check, ScanTracker $tracker): JsonResponse
    {
        $log = CheckLog::query()->findOrFail(preg_match('/^[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26}$/', $check) ? $check : '');
        $scan = $log->scan_id !== null ? Scan::find($log->scan_id) : null;
        if ($scan !== null && ! $scan->isFinished()) {
            try {
                $tracker->refresh($scan);
                $log->refresh();
            } catch (EngineException) {
                // The engine is busy or down: the last known state is answered.
            }
        }

        return Envelope::ok(self::row($log, $scan));
    }

    /** @return array<string, mixed> */
    private static function row(CheckLog $log, ?Scan $scan): array
    {
        $finished = $scan?->isFinished() ?? false;

        return [
            'id' => $log->id,
            'url' => $log->url,
            'host' => $log->host,
            'intent' => $log->intent,
            'intent_label' => CheckLog::intentLabel($log->intent),
            'again' => $log->again,
            'javascript' => $log->javascript,
            'max_pages' => $log->max_pages,
            'status' => $log->status,
            'verdict' => $log->verdict,
            'pages_checked' => $log->pages_checked,
            'serious_issues' => $log->serious_issues,
            'started_at' => $log->created_at?->toIso8601String(),
            'finished_at' => $log->finished_at?->toIso8601String(),
            // The report while the check is kept (seo:prune deletes it), then null.
            'report' => $scan === null ? null : [
                'url' => route($finished ? 'scans.results' : 'scans.show', $scan),
                'pdf' => $scan->status === 'done' ? route('scans.download', [$scan, 'pdf']) : null,
                'kept_until' => $scan->keptUntil()?->toIso8601String(),
            ],
        ];
    }
}
