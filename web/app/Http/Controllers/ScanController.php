<?php

namespace App\Http\Controllers;

use App\Models\CheckLog;
use App\Models\Scan;
use App\Services\AppSettings;
use App\Services\CheckAlerts;
use App\Services\EngineException;
use App\Services\ScanTracker;
use App\Services\SeoEngine;
use App\Support\ReportView;
use App\Support\ScanProgress;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Cache;
use Illuminate\Validation\Rule;
use Illuminate\Validation\ValidationException;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;
use Symfony\Component\HttpFoundation\Response;

class ScanController extends Controller
{
    public function __construct(
        private readonly SeoEngine $engine,
        private readonly ScanTracker $tracker,
        private readonly AppSettings $settings,
        private readonly CheckAlerts $alerts,
    ) {}

    public function home(): InertiaResponse
    {
        // A public app: no shared list of checks. Each visitor's own recent
        // checks live in their browser (localStorage), never on the server.
        return Inertia::render('Home', [
            'limits' => $this->settings->pageLimits(),
            'paused' => $this->settings->pauseMessage(),
            'intents' => collect(CheckLog::INTENTS)->map(fn ($label, $key) => ['key' => $key, 'label' => $label])->values()->all(),
        ]);
    }

    public function start(Request $request): RedirectResponse
    {
        if ($paused = $this->settings->pauseMessage()) {
            return back()->withInput()->withErrors(['url' => $paused]);
        }
        $limits = $this->settings->pageLimits();
        $data = $request->validate([
            'url' => ['required', 'string', 'max:2000'],
            'max_pages' => ['nullable', 'integer', 'in:'.implode(',', $limits)],
            'render_javascript' => ['sometimes', 'boolean'],
            'intent' => ['required', 'string', Rule::in(array_keys(CheckLog::INTENTS))],
        ], [
            'intent.required' => 'Choose what brings you here.',
            'intent.in' => 'Choose what brings you here.',
        ]);
        $maxPages = (int) ($data['max_pages'] ?? $limits[0]);
        [$origin, $host] = $this->resolve($data['url']);

        try {
            [$website, $crawl] = $this->engine->startCheck($origin, $host, $maxPages, (bool) ($data['render_javascript'] ?? false));
        } catch (EngineException $e) {
            return back()->withInput()->withErrors(['url' => $e->getMessage()]);
        }

        $scan = $this->claim($request, $crawl, [
            'url' => $origin,
            'host' => $host,
            'max_pages' => $maxPages,
            'website_id' => $website['id'],
            'status' => 'running',
            'intent' => $data['intent'],
        ]);
        if ($scan === null) {
            return back()->withInput()->withErrors(['url' => self::busyMessage($host)]);
        }
        if ($scan->wasRecentlyCreated) {
            $this->alerts->started($scan, javascript: (bool) ($data['render_javascript'] ?? false));
        }

        return redirect()->route('scans.show', $scan);
    }

    public function show(Scan $scan): InertiaResponse|RedirectResponse
    {
        if ($scan->status === 'done') {
            return redirect()->route('scans.results', $scan);
        }

        return Inertia::render('Progress', [
            'scan' => $this->scanProps($scan),
            'steps' => collect(ScanProgress::STEPS)->map(fn ($label, $key) => ['key' => $key, 'label' => $label])->values()->all(),
            'poll' => (float) config('seo.poll_seconds'),
        ]);
    }

    public function status(Scan $scan): JsonResponse
    {
        try {
            $crawl = $this->engine->crawl($scan->crawl_id);
            $now = $crawl['status'] === 'running'
                ? array_column($this->engine->crawlPages($scan->crawl_id, 'fetching', 8), 'url')
                : [];
        } catch (EngineException $e) {
            return response()->json(['state' => 'unreachable', 'error' => $e->getMessage()], 503);
        }

        $progress = ScanProgress::from($crawl, $now, $scan->host);
        if ($scan->status === 'cancelled') {
            // Stopped by the visitor: final here at once, while the engine
            // takes its last second to drop the requests still in flight.
            $progress = ScanProgress::stopped($progress);
        }
        $progress['recent'] = $this->recent($scan, $progress['checking_now']);

        if (! ScanTracker::stillRunning($progress) && ! $scan->isFinished()) {
            $this->tracker->finish($scan, $progress);
        }
        $progress['results_url'] = route('scans.results', $scan);

        return response()->json($progress);
    }

    /** Stop a check (see ScanTracker::stop). */
    public function cancel(Scan $scan): RedirectResponse
    {
        $error = $this->tracker->stop($scan);
        if ($error !== null) {
            return back()->withErrors(['cancel' => $error]);
        }

        return redirect()->route('scans.show', $scan);
    }

    public function again(Request $request, Scan $scan): RedirectResponse
    {
        if ($paused = $this->settings->pauseMessage()) {
            return back()->withErrors(['again' => $paused]);
        }
        // An optional bigger page limit, offered when a check stopped at its
        // limit while the sitemap lists more pages.
        $data = $request->validate([
            'max_pages' => ['nullable', 'integer', 'in:'.implode(',', $this->settings->pageLimits())],
        ]);
        $maxPages = (int) ($data['max_pages'] ?? min($scan->max_pages, $this->settings->maxPageLimit()));
        try {
            [$website, $crawl] = $this->engine->startCheck($scan->url, $scan->host, $maxPages);
        } catch (EngineException $e) {
            return back()->withErrors(['again' => $e->getMessage()]);
        }
        $next = $this->claim(
            $request,
            $crawl,
            $scan->only('url', 'host', 'intent') + ['max_pages' => $maxPages, 'website_id' => $website['id'], 'status' => 'running']
        );
        if ($next === null) {
            return back()->withErrors(['again' => self::busyMessage($scan->host)]);
        }
        if ($next->wasRecentlyCreated) {
            $this->alerts->started($next, again: true);
        }

        return redirect()->route('scans.show', $next);
    }

    /**
     * The visitor's scan for the crawl the engine started. The engine runs one
     * crawl per site at a time and answers a second start with the crawl that
     * is already running. When that crawl is another visitor's, it is not
     * shared: its page limit may differ, and its link would land in this
     * visitor's recent checks. A repeat start of the visitor's own check (a
     * double click, Back) goes to that check.
     *
     * @param  array<string, mixed>  $crawl
     * @param  array<string, mixed>  $attributes
     */
    private function claim(Request $request, array $crawl, array $attributes): ?Scan
    {
        $started = (array) $request->session()->get('started_scans', []);
        $scan = Scan::firstOrCreate(['crawl_id' => $crawl['id']], $attributes);
        if (! $scan->wasRecentlyCreated) {
            return in_array($scan->id, $started, true) ? $scan : null;
        }
        $request->session()->put('started_scans', array_slice([...$started, $scan->id], -20));

        return $scan;
    }

    private static function busyMessage(string $host): string
    {
        return "Someone else is checking $host right now. Try again in a few minutes, when that check has finished.";
    }

    public function results(Scan $scan): InertiaResponse|RedirectResponse
    {
        if (! $scan->isFinished()) {
            return redirect()->route('scans.show', $scan);
        }
        try {
            $report = $this->engine->report($scan->website_id);
        } catch (EngineException $e) {
            return Inertia::render('Unavailable', ['scan' => $this->scanProps($scan), 'message' => $e->getMessage()]);
        }
        $view = new ReportView($report);
        $glossaryText = collect($report['action_plan'] ?? [])->map(fn ($i) => $i['title'].' '.$i['recommendation'].' '.$i['impact'])->join(' ')
            .' '.collect($report['findings']['by_category'] ?? [])->flatMap(fn ($c) => array_column($c['rules'], 'title'))->join(' ');

        return Inertia::render('Results', [
            'scan' => $this->scanProps($scan),
            'report' => $report,
            'verdict' => $view->verdict(),
            'facts' => $view->facts(),
            'panel' => $view->panel(),
            'severity_bar' => $view->severityBar(),
            'changes' => $view->changes(),
            'glossary' => ReportView::glossary($glossaryText),
            'newer' => ($report['basis']['crawl']['id'] ?? null) !== $scan->crawl_id,
            'again_limit' => $this->againLimit($report, $scan),
        ]);
    }

    /**
     * The page limit to offer for a new check: the smallest configured limit
     * that reaches the engine's suggestion, or the largest, and only when it
     * is bigger than this check's limit.
     */
    private function againLimit(array $report, Scan $scan): ?int
    {
        $wanted = (int) ($report['insights']['rerun']['suggested_max_pages'] ?? 0);
        if ($wanted <= 0) {
            return null;
        }
        $limits = collect($this->settings->pageLimits())->sort()->values();
        $pick = $limits->first(fn ($n) => $n >= $wanted) ?? $limits->last();

        return $pick > $scan->max_pages ? $pick : null;
    }

    public function download(Request $request, Scan $scan, string $format): Response
    {
        $types = [
            'markdown' => ['md', 'text/markdown; charset=utf-8'],
            'html' => ['html', 'text/html; charset=utf-8'],
            'pdf' => ['pdf', 'application/pdf'],
            'csv' => ['csv', 'text/csv; charset=utf-8'],
        ];
        abort_unless(isset($types[$format]), 404);
        if ($format === 'csv') {
            abort_unless($this->canDownloadEvidence($request), 403);
        }
        [$ext, $type] = $types[$format];
        $body = $this->engine->export($scan->website_id, $format);
        $name = 'seo-report-'.preg_replace('/[^a-z0-9.-]/i', '', $scan->host).'-'.now()->format('Ymd').'.'.$ext;

        $headers = [
            'Content-Type' => $type,
            'Content-Disposition' => 'attachment; filename="'.$name.'"',
            'X-Content-Type-Options' => 'nosniff',
        ];
        if ($format === 'csv') {
            $headers['Cache-Control'] = 'private, no-store';
        }
        if ($format === 'html') {
            // Crawled text is untrusted: no scripts, no remote loads.
            $headers['Content-Security-Policy'] = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox";
        }

        return response($body, 200, $headers);
    }

    // ------------------------------------------------------------------

    private function canDownloadEvidence(Request $request): bool
    {
        return app()->environment('local')
            && in_array($request->server('REMOTE_ADDR'), ['127.0.0.1', '::1'], true)
            && ! $request->server('HTTP_X_FORWARDED_FOR')
            && ! $request->server('HTTP_X_REAL_IP')
            && ! $request->server('HTTP_FORWARDED');
    }

    /** @return array<string, mixed> */
    private function scanProps(Scan $scan): array
    {
        return [
            'id' => $scan->id,
            'host' => $scan->host,
            'url' => $scan->url,
            'max_pages' => $scan->max_pages,
            'status' => $scan->status,
            'error' => $scan->error,
            'created_at' => $scan->created_at?->toIso8601String(),
            'delete_after' => $this->deleteAfter($scan),
            'links' => [
                'show' => route('scans.show', $scan),
                'status' => route('scans.status', $scan),
                'results' => route('scans.results', $scan),
                'cancel' => route('scans.cancel', $scan),
                'again' => route('scans.again', $scan),
                'markdown' => route('scans.download', [$scan, 'markdown']),
                'pdf' => route('scans.download', [$scan, 'pdf']),
                'csv' => $this->canDownloadEvidence(request()) ? route('scans.download', [$scan, 'csv']) : null,
                'quote' => route('scans.quote', $scan),
            ],
        ];
    }

    /** When seo:prune deletes this check (null while it runs or when deletion is off). */
    private function deleteAfter(Scan $scan): ?string
    {
        return $scan->keptUntil()?->toIso8601String();
    }

    /**
     * Normalises the typed address. Network requests and redirects are
     * handled exclusively by the engine's guarded fetcher.
     *
     * @return array{0: string, 1: string} origin and host
     */
    private function resolve(string $input): array
    {
        $input = trim($input);
        if (! preg_match('#^[a-z][a-z0-9+.-]*://#i', $input)) {
            $input = 'https://'.$input;
        }
        $parts = parse_url($input);
        $scheme = strtolower($parts['scheme'] ?? '');
        $host = strtolower($parts['host'] ?? '');
        $fail = fn (string $m) => throw ValidationException::withMessages(['url' => $m]);

        if (! in_array($scheme, ['http', 'https'], true) || $host === '' || ! str_contains($host, '.') || isset($parts['user']) || isset($parts['pass']) || (isset($parts['port']) && ! in_array($parts['port'], [80, 443], true))) {
            $fail('Enter a website address, for example example.com.');
        }
        $ip = gethostbyname($host);
        if ($ip === $host && ! filter_var($host, FILTER_VALIDATE_IP)) {
            $fail("Couldn't find $host. Check the spelling.");
        }
        if (! filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE)) {
            $fail('That address points to a private network. Only public websites can be checked.');
        }

        $origin = "$scheme://$host";

        return [$origin, $host];
    }

    /**
     * Rolling list of addresses seen being checked, newest first.
     *
     * @param  list<string>  $now
     * @return list<string>
     */
    private function recent(Scan $scan, array $now): array
    {
        $key = "scan:{$scan->id}:recent";
        $list = Cache::get($key, []);
        foreach ($now as $p) {
            if (! in_array($p, $list, true)) {
                array_unshift($list, $p);
            }
        }
        $list = array_slice($list, 0, 12);
        Cache::put($key, $list, now()->addHours(6));

        return $list;
    }
}
