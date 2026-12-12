<?php

namespace App\Http\Controllers;

use App\Models\Scan;
use App\Services\EngineException;
use App\Services\SeoEngine;
use App\Support\ReportView;
use App\Support\ScanProgress;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;
use Illuminate\Validation\ValidationException;
use Illuminate\View\View;
use Symfony\Component\HttpFoundation\Response;

class ScanController extends Controller
{
    public function __construct(private readonly SeoEngine $engine) {}

    public function home(): View
    {
        return view('scans.home', [
            'recent' => Scan::latest()->limit(12)->get(),
            'limits' => config('seo.page_limits'),
        ]);
    }

    public function start(Request $request): RedirectResponse
    {
        $limits = config('seo.page_limits');
        $data = $request->validate([
            'url' => ['required', 'string', 'max:2000'],
            'max_pages' => ['nullable', 'integer', 'in:'.implode(',', $limits)],
        ]);
        $maxPages = (int) ($data['max_pages'] ?? $limits[0]);
        [$origin, $host] = $this->resolve($data['url']);

        try {
            $website = $this->engine->websiteFor($origin, $host, $maxPages);
            $crawl = $this->engine->startCrawl((string) $website['id']);
        } catch (EngineException $e) {
            return back()->withInput()->withErrors(['url' => $e->getMessage()]);
        }

        $scan = Scan::firstOrCreate(
            ['crawl_id' => $crawl['id']],
            [
                'url' => $origin,
                'host' => $host,
                'max_pages' => $maxPages,
                'website_id' => $website['id'],
                'status' => 'running',
            ]
        );

        return redirect()->route('scans.show', $scan);
    }

    public function show(Scan $scan): View|RedirectResponse
    {
        if ($scan->status === 'done') {
            return redirect()->route('scans.results', $scan);
        }

        return view('scans.progress', [
            'scan' => $scan,
            'steps' => ScanProgress::STEPS,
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
        $progress['recent'] = $this->recent($scan, $progress['checking_now']);

        if ($progress['state'] !== 'running' && $progress['state'] !== 'paused' && ! $scan->isFinished()) {
            $this->finish($scan, $progress);
        }
        $progress['results_url'] = route('scans.results', $scan);

        return response()->json($progress);
    }

    public function cancel(Scan $scan): RedirectResponse
    {
        try {
            $this->engine->cancelCrawl($scan->crawl_id);
        } catch (EngineException $e) {
            return back()->withErrors(['cancel' => $e->getMessage()]);
        }

        return redirect()->route('scans.show', $scan);
    }

    public function again(Scan $scan): RedirectResponse
    {
        try {
            $website = $this->engine->websiteFor($scan->url, $scan->host, $scan->max_pages);
            $crawl = $this->engine->startCrawl((string) $website['id']);
        } catch (EngineException $e) {
            return back()->withErrors(['again' => $e->getMessage()]);
        }
        $next = Scan::firstOrCreate(
            ['crawl_id' => $crawl['id']],
            $scan->only('url', 'host', 'max_pages') + ['website_id' => $website['id'], 'status' => 'running']
        );

        return redirect()->route('scans.show', $next);
    }

    public function results(Scan $scan): View|RedirectResponse
    {
        if (! $scan->isFinished()) {
            return redirect()->route('scans.show', $scan);
        }
        try {
            $report = $this->engine->report($scan->website_id);
        } catch (EngineException $e) {
            return view('scans.unavailable', ['scan' => $scan, 'message' => $e->getMessage()]);
        }
        $view = new ReportView($report);

        return view('scans.results', [
            'scan' => $scan,
            'v' => $view,
            'r' => $report,
            'newer' => ($report['basis']['crawl']['id'] ?? null) !== $scan->crawl_id,
        ]);
    }

    public function download(Scan $scan, string $format): Response
    {
        abort_unless(in_array($format, ['markdown', 'html'], true), 404);
        $body = $this->engine->export($scan->website_id, $format);
        $ext = $format === 'markdown' ? 'md' : 'html';
        $name = 'seo-report-'.preg_replace('/[^a-z0-9.-]/i', '', $scan->host).'-'.now()->format('Ymd').'.'.$ext;

        return response($body, 200, [
            'Content-Type' => $format === 'markdown' ? 'text/markdown; charset=utf-8' : 'text/html; charset=utf-8',
            'Content-Disposition' => 'attachment; filename="'.$name.'"',
        ]);
    }

    // ------------------------------------------------------------------

    /**
     * Normalises the typed address and follows its redirects once, so the
     * engine starts from the address the site really uses (for example
     * https://www. instead of the bare domain).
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

        if (! in_array($scheme, ['http', 'https'], true) || $host === '' || ! str_contains($host, '.')) {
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
        try {
            // Headers are enough to learn the final address; the body is
            // never downloaded ('stream'), so slow or heavy pages don't matter.
            $res = Http::connectTimeout(8)->timeout(20)
                ->withOptions(['stream' => true])
                ->withHeaders(['User-Agent' => 'SEO-Check/1.0'])
                ->get($origin.'/');
            $final = $res->effectiveUri();
            if ($final !== null && in_array($final->getScheme(), ['http', 'https'], true) && $final->getHost() !== '') {
                $origin = $final->getScheme().'://'.strtolower($final->getHost());
                $host = strtolower($final->getHost());
            }
        } catch (\Throwable) {
            $fail("Couldn't reach $host. Check the address, or try again if the site is slow.");
        }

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

    /** @param array<string, mixed> $progress */
    private function finish(Scan $scan, array $progress): void
    {
        $scan->status = $progress['state'];
        $scan->error = $progress['error'];
        $scan->finished_at = now();
        if ($progress['state'] === 'done') {
            try {
                $v = new ReportView($this->engine->report($scan->website_id));
                $scan->verdict = $v->verdict()['word'];
                $scan->pages_checked = (int) $v->r['summary']['pages_checked'];
                $o = $v->r['summary']['open_findings'];
                $scan->serious_issues = (int) $o['critical'] + (int) $o['high'];
            } catch (EngineException) {
                // The results page loads the report again.
            }
        }
        $scan->save();
    }
}
