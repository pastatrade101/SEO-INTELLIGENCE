<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\Scan;
use App\Services\EngineException;
use App\Services\ScanTracker;
use App\Services\SeoEngine;
use App\Support\AdminRows;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/** Every check started from the public page, until seo:prune deletes it. */
class CheckController extends Controller
{
    public const STATUSES = ['running', 'done', 'failed', 'cancelled'];

    public function index(Request $request, ScanTracker $tracker): InertiaResponse
    {
        $filters = $request->validate([
            'q' => ['nullable', 'string', 'max:255'],
            'status' => ['nullable', 'in:'.implode(',', self::STATUSES)],
        ]);
        $tracker->refreshRunning();
        // A part of a domain; LIKE wildcards are dropped, not searched for.
        $search = strtolower(str_replace(['%', '_', '\\'], '', trim((string) ($filters['q'] ?? ''))));

        $page = Scan::query()
            ->when($search !== '', fn ($q) => $q->whereLike('host', "%$search%"))
            ->when($filters['status'] ?? null, fn ($q, $status) => $q->where('status', $status))
            ->latest()
            ->orderByDesc('id')
            ->paginate(25)
            ->withQueryString();

        return Inertia::render('Admin/Checks', [
            'checks' => [
                'rows' => AdminRows::checks($page->getCollection()),
                'total' => $page->total(),
                'from' => $page->firstItem(),
                'to' => $page->lastItem(),
                'prev' => $page->previousPageUrl(),
                'next' => $page->nextPageUrl(),
            ],
            'filters' => ['q' => $search, 'status' => $filters['status'] ?? ''],
            'counts' => Scan::query()->selectRaw('status, count(*) as n')->groupBy('status')->pluck('n', 'status'),
        ]);
    }

    public function stop(Scan $scan, ScanTracker $tracker): RedirectResponse
    {
        if ($scan->isFinished()) {
            return back()->with('notice', "The check of $scan->host had already ended.");
        }
        $error = $tracker->stop($scan);
        if ($error !== null) {
            return back()->withErrors(['check' => "Could not stop the check of $scan->host: $error"]);
        }

        return back()->with('notice', $scan->status === 'cancelled'
            ? "Stopped the check of $scan->host."
            : "The check of $scan->host had already ended.");
    }

    /**
     * Deletes a check. When it is the last kept check of its site, the
     * engine's data for the site goes too, as seo:prune would do it.
     */
    public function destroy(Scan $scan, SeoEngine $engine): RedirectResponse
    {
        if (! $scan->isFinished()) {
            return back()->withErrors(['check' => "Stop the check of $scan->host before deleting it."]);
        }
        $others = Scan::query()->where('website_id', $scan->website_id)->whereKeyNot($scan->getKey())->count();
        if ($others === 0) {
            try {
                $result = $engine->deleteWebsite($scan->website_id);
            } catch (EngineException $e) {
                return back()->withErrors(['check' => "Could not delete the engine's data for $scan->host: {$e->getMessage()}"]);
            }
            if ($result === 'busy') {
                return back()->withErrors(['check' => "The engine is still finishing $scan->host. Try again in a minute."]);
            }
        }
        $scan->delete();

        return back()->with('notice', $others === 0
            ? "Deleted the check of $scan->host and everything the engine stored for the site."
            : "Deleted the check of $scan->host. The site's engine data stays for its other ".($others === 1 ? 'check' : "$others checks").'.');
    }
}
