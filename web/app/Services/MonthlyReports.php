<?php

namespace App\Services;

use App\Models\ClientSite;
use App\Models\MonitorDaily;
use App\Models\MonthlyReport;
use App\Models\Renewal;
use Carbon\CarbonInterface;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Log;

/**
 * Monthly client reports. From the 1st (report hour, local time) each site
 * on a plan gets a report for the month before: a fresh crawl starts for the
 * SEO Health score (one from the last few days is reused), and once it is
 * analysed (or has waited long enough) the month's numbers are frozen into
 * the report, which waits for the admin's review. One e-mail tells the admin
 * when a month's reports are ready.
 */
class MonthlyReports
{
    // Days into the month in which missing reports are still created (catch-up
    // after downtime; a report deleted later is not created again).
    private const START_WINDOW_DAYS = 3;

    public function __construct(
        private readonly MaintenanceEngine $engine,
        private readonly MonitorRollup $rollup,
        private readonly MonitorMailer $mail,
    ) {}

    /** Creates and starts last month's reports when they are due. Returns how many. */
    public function startDue(?CarbonInterface $now = null): int
    {
        $now = ($now ?? now())->copy()->setTimezone(Renewals::tz());
        if ($now->day > self::START_WINDOW_DAYS || ($now->day === 1 && $now->hour < (int) config('seo.monitor.report_hour', 2))) {
            return 0;
        }
        $month = $now->copy()->startOfMonth()->subMonth()->format('Y-m');
        $n = 0;
        foreach (ClientSite::whereIn('status', ['trial', 'active'])->whereNotNull('plan_id')->get() as $site) {
            if (! self::coversMonth($site, $month) || MonthlyReport::where('client_site_id', $site->id)->where('month', $month)->exists()) {
                continue;
            }
            $this->create($site, $month, automatic: true);
            $n++;
        }

        return $n;
    }

    /** Whether the site was watched during any of the month. */
    public static function coversMonth(ClientSite $site, string $month): bool
    {
        $since = ($site->started_on ?? $site->created_at)?->toDateString();
        $end = Carbon::createFromFormat('!Y-m', $month)->endOfMonth()->toDateString();

        return $since === null || $since <= $end;
    }

    /** A new report for the site and month, with its crawl started. */
    public function create(ClientSite $site, string $month, bool $automatic = false): MonthlyReport
    {
        $r = new MonthlyReport;
        $r->client_site_id = $site->id;
        $r->month = $month;
        $r->automatic = $automatic;
        $r->save();
        $this->begin($r);

        return $r;
    }

    /** Starts (or reuses) the crawl for the report's SEO score. */
    public function begin(MonthlyReport $r): void
    {
        $site = $r->site;
        $r->status = 'building';
        $r->error = null;
        $r->crawl_id = null;
        try {
            $since = now()->subDays((int) config('seo.monitor.report_reuse_crawl_days', 3));
            $crawls = $this->engine->crawls($site->engine_website_id);
            $recent = collect($crawls)->first(fn ($c) => $c['status'] === 'completed' && ! empty($c['analysis'])
                && ! empty($c['finished_at']) && Carbon::parse($c['finished_at'])->gt($since));
            $running = collect($crawls)->first(fn ($c) => in_array($c['status'], ['queued', 'running', 'paused'], true));
            $crawl = $recent ?? $running ?? $this->engine->startCrawl($site->engine_website_id, (int) config('seo.monitor.report_max_pages', 500));
            $r->crawl_id = (string) $crawl['id'];
        } catch (\Throwable $e) {
            $r->error = mb_substr('The SEO check could not start: '.$e->getMessage(), 0, 500);
        }
        $r->save();
    }

    /** Builds every report whose crawl is done or has waited long enough. Returns how many. */
    public function advance(): int
    {
        $n = 0;
        foreach (MonthlyReport::where('status', 'building')->get() as $r) {
            $n += $this->advanceOne($r) ? 1 : 0;
        }

        return $n;
    }

    /** Builds one report if its crawl is done or has waited long enough. */
    public function advanceOne(MonthlyReport $r): bool
    {
        if ($r->status !== 'building') {
            return false;
        }
        if ($r->crawl_id && $r->created_at->gt(now()->subHours((int) config('seo.monitor.report_crawl_wait_hours', 8)))) {
            try {
                $c = $this->engine->crawl($r->crawl_id);
                $busy = in_array($c['status'], ['queued', 'running', 'paused'], true) || ($c['status'] === 'completed' && empty($c['analysis']));
            } catch (\Throwable) {
                $busy = false;
            }
            if ($busy) {
                return false;
            }
        }
        $this->build($r);

        return true;
    }

    /** Freezes the month's numbers into the report and marks it ready. */
    public function build(MonthlyReport $r): void
    {
        try {
            $r->metrics = $this->metrics($r);
            $r->status = 'ready';
            $r->built_at = now();
            if (! $r->automatic) {
                $r->ready_notice_at ??= now();
            }
        } catch (\Throwable $e) {
            $r->status = 'failed';
            $r->error = mb_substr($e->getMessage(), 0, 500);
            Log::warning('Monthly report not built', ['report' => $r->id, 'error' => $e->getMessage()]);
        }
        $r->save();
    }

    /** One e-mail per month once all its automatic reports are built. Returns how many e-mails. */
    public function notifyReady(): int
    {
        $sent = 0;
        $pending = MonthlyReport::with('site')->where('automatic', true)->whereNull('ready_notice_at')->whereIn('status', ['ready', 'failed'])->get()->groupBy('month');
        foreach ($pending as $month => $reports) {
            if (MonthlyReport::where('month', $month)->where('automatic', true)->where('status', 'building')->exists()) {
                continue;
            }
            if (! $this->mail->configured()) {
                Log::warning('Monthly reports are ready but e-mail is not set up.', ['month' => $month]);

                continue;
            }
            $this->mail->reportsReady((string) $month, $reports);
            MonthlyReport::whereIn('id', $reports->pluck('id'))->update(['ready_notice_at' => now()]);
            $sent++;
        }

        return $sent;
    }

    /**
     * The report's numbers: uptime and response times from the daily
     * roll-ups of the home page check, incidents from the engine, renewal
     * dates, and the SEO Health score of the report's crawl.
     *
     * @return array<string, mixed>
     */
    public function metrics(MonthlyReport $r): array
    {
        $site = ClientSite::with(['client', 'plan', 'renewals'])->findOrFail($r->client_site_id);
        $tz = Renewals::tz();
        $today = Renewals::today();
        $start = Carbon::createFromFormat('!Y-m', $r->month, $tz)->startOfMonth();
        $end = $start->copy()->endOfMonth()->startOfDay();
        $partial = $end->gte($today);
        $lastDay = $partial ? $today->copy()->subDay() : $end;
        $since = Carbon::parse(($site->started_on ?? $site->created_at ?? $start)->toDateString(), $tz)->startOfDay();
        $first = $start->copy()->max($since);

        $this->rollup->run(null, $site);
        $monitors = collect($this->engine->monitors($site->engine_website_id));
        $home = $monitors->first(fn ($m) => $m['kind'] === 'http' && $m['name'] === 'Home page') ?? $monitors->firstWhere('kind', 'http');
        $rows = $home && $first->lte($lastDay)
            ? MonitorDaily::where('monitor_id', $home['id'])->whereBetween('day', [$first->toDateString(), $lastDay->toDateString()])->get()->keyBy('day')
            : collect();

        $days = [];
        for ($d = $start->copy(); $d->lte($end); $d->addDay()) {
            $row = $rows[$d->toDateString()] ?? null;
            $days[] = [
                'day' => $d->toDateString(),
                'checks' => $row?->checks ?? 0,
                'percent' => $row && $row->checks > 0 ? round(100 * ($row->checks - $row->down) / $row->checks, 2) : null,
                'downtime_minutes' => $row?->downtime_minutes ?? 0,
                'p50_ms' => $row?->latency_p50_ms,
                'p95_ms' => $row?->latency_p95_ms,
            ];
        }
        $checks = (int) $rows->sum('checks');
        $down = (int) $rows->sum('down');
        $timed = $rows->filter(fn ($x) => $x->latency_avg_ms !== null && $x->checks > 0);
        $weight = (int) $timed->sum('checks');
        $weighted = fn (string $col) => $weight > 0 ? (int) round($timed->sum(fn ($x) => $x->{$col} * $x->checks) / $weight) : null;

        // Incidents opened in the period. "Monitor offline" incidents are
        // about this server, not the site, and have no website.
        $from = $first->copy()->utc();
        $to = $partial ? now() : $end->copy()->addDay()->utc();
        $incidents = collect($this->engine->incidents(null, $site->engine_website_id, 200))
            ->filter(fn ($i) => ($i['source'] ?? 'monitor') === 'monitor')
            ->filter(fn ($i) => Carbon::parse($i['opened_at'])->betweenIncluded($from, $to))
            ->sortBy('opened_at')
            ->map(fn ($i) => [
                'opened_at' => Carbon::parse($i['opened_at'])->toIso8601String(),
                'resolved_at' => isset($i['resolved_at']) ? Carbon::parse($i['resolved_at'])->toIso8601String() : null,
                'minutes' => (int) max(1, round(Carbon::parse($i['opened_at'])->diffInSeconds(isset($i['resolved_at']) ? Carbon::parse($i['resolved_at']) : $to->copy()->min(now())) / 60)),
                'title' => (string) $i['title'],
                'severity' => (string) $i['severity'],
                'resolution' => $i['resolution'] ?? null,
                'outage' => str_starts_with((string) $i['title'], 'Website is down'),
            ])
            ->values()->all();

        // Form checks: days passed out of days checked, with the reason for
        // each failed day. Weekly test messages: tests passed out of tests
        // sent; a week the test could not be sent (our inbox) is listed too.
        $forms = $monitors->whereIn('kind', ['form', 'submit'])->sortBy(fn ($m) => $m['kind'] === 'submit' ? 1 : 0)
            ->map(function ($m) use ($first, $lastDay) {
                $days = $first->lte($lastDay)
                    ? MonitorDaily::where('monitor_id', $m['id'])->whereBetween('day', [$first->toDateString(), $lastDay->toDateString()])
                        ->where('checks', '>', 0)->orderBy('day')->get()
                    : collect();
                if ($m['kind'] === 'submit') {
                    $sent = $days->filter(fn (MonitorDaily $d) => $d->up + $d->down > 0);

                    return [
                        'name' => (string) $m['name'],
                        'page' => (string) ($m['config']['page'] ?? $m['target']),
                        'test' => true,
                        'days_checked' => $sent->count(),
                        'days_passed' => $sent->filter(fn (MonitorDaily $d) => $d->down === 0)->count(),
                        'failures' => $days->filter(fn (MonitorDaily $d) => $d->down > 0 || $d->up + $d->down === 0)
                            ->map(fn (MonitorDaily $d) => ['day' => $d->day, 'note' => $d->down > 0
                                ? $d->note
                                : 'no test message was sent that week (a problem on our side, not your website)'])
                            ->values()->all(),
                    ];
                }

                return [
                    'name' => (string) $m['name'],
                    'page' => (string) $m['target'],
                    'test' => false,
                    'days_checked' => $days->count(),
                    'days_passed' => $days->where('down', 0)->count(),
                    'failures' => $days->where('down', '>', 0)->map(fn (MonitorDaily $d) => ['day' => $d->day, 'note' => $d->note])->values()->all(),
                ];
            })->values()->all();

        $order = array_flip(array_keys(Renewal::KINDS));
        $renewals = $site->renewals->where('kind', '!=', 'plan')
            ->sortBy(fn ($x) => $order[$x->kind] ?? 99)
            ->map(fn (Renewal $x) => [
                'kind' => $x->kind,
                'label' => $x->label,
                'provider' => $x->provider,
                'expires_on' => $x->expires_on?->toDateString(),
                'auto_renews' => $x->auto_renews,
            ])->values()->all();

        [$seo, $seoNote] = $this->seo($r, $site);
        $trend = MonthlyReport::where('client_site_id', $site->id)->where('month', '<', $r->month)->whereNotNull('metrics')
            ->orderByDesc('month')->limit(5)->get()->reverse()
            ->map(fn (MonthlyReport $x) => ['month' => $x->month, 'score' => $x->metrics['seo']['score'] ?? null])
            ->values()->all();
        if ($seo) {
            $seo['previous'] = collect($trend)->whereNotNull('score')->last()['score'] ?? null;
        }
        $trend[] = ['month' => $r->month, 'score' => $seo['score'] ?? null];

        return [
            'version' => 1,
            'site' => ['host' => $site->host, 'domain' => $site->domain(), 'url' => $site->url],
            'client' => ['name' => $site->client->name, 'contact_name' => $site->client->contact_name],
            'plan' => $site->plan?->name,
            'period' => [
                'month' => $r->month,
                'from' => $first->toDateString(),
                'to' => $lastDay->toDateString(),
                'partial' => $partial,
                'watched_since' => $since->toDateString(),
            ],
            'uptime' => [
                'percent' => $checks > 0 ? round(100 * ($checks - $down) / $checks, 2) : null,
                'checks' => $checks,
                'down_checks' => $down,
                'downtime_minutes' => (int) $rows->sum('downtime_minutes'),
                'interval_seconds' => (int) ($home['interval_seconds'] ?? 0),
            ],
            'response' => ['avg_ms' => $weighted('latency_avg_ms'), 'p50_ms' => $weighted('latency_p50_ms'), 'p95_ms' => $weighted('latency_p95_ms')],
            'days' => $days,
            'incidents' => $incidents,
            'renewals' => $renewals,
            'forms' => $forms,
            'watched' => $monitors->map(fn ($m) => [
                'kind' => $m['kind'],
                'name' => $m['name'],
                'interval_seconds' => (int) $m['interval_seconds'],
                'state' => ($m['enabled'] ?? true) ? $m['state'] : 'off',
            ])->values()->all(),
            'seo' => $seo,
            'seo_note' => $seoNote,
            'trend' => $trend,
            'built_at' => now()->toIso8601String(),
        ];
    }

    /**
     * The SEO part of the report from its crawl, or a note why there is none.
     *
     * @return array{0: array<string, mixed>|null, 1: string|null}
     */
    private function seo(MonthlyReport $r, ClientSite $site): array
    {
        if (! $r->crawl_id) {
            return [null, $r->error ? 'The SEO check could not run this month.' : 'No SEO check this month.'];
        }
        try {
            $crawl = $this->engine->crawl($r->crawl_id);
            if ($crawl['status'] !== 'completed' || empty($crawl['analysis'])) {
                return [null, 'The SEO check did not finish in time, so there is no new score this month.'];
            }
            $rep = $this->engine->siteReport($site->engine_website_id);
        } catch (EngineException) {
            return [null, 'The SEO check could not be read.'];
        }
        $fixed = collect($rep['changes'] ?? [])->where('kind', 'resolved');

        return [[
            'score' => isset($rep['health']['score']) ? (int) $rep['health']['score'] : null,
            'label' => $rep['health']['label'] ?? null,
            'pages_checked' => (int) ($rep['summary']['pages_checked'] ?? 0),
            'crawled_at' => $crawl['finished_at'] ?? null,
            'open' => $rep['summary']['open_findings'] ?? null,
            'fixed_count' => (int) ($rep['summary']['changes_since_previous_crawl']['resolved'] ?? $fixed->count()),
            'fixed' => $fixed->pluck('title')->unique()->take(6)->values()->all(),
            'top_fixes' => collect($rep['action_plan'] ?? [])->take(3)->map(fn ($a) => [
                'title' => $a['title'],
                'recommendation' => $a['recommendation'] ?? null,
                'impact' => $a['impact'] ?? null,
                'severity' => $a['severity'] ?? null,
                'affected_pages' => (int) ($a['affected_pages'] ?? 0),
            ])->values()->all(),
        ], null];
    }
}
