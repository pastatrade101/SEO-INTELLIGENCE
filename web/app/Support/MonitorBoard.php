<?php

namespace App\Support;

use App\Models\ClientSite;
use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use Illuminate\Support\Carbon;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Cache;

/**
 * The status board: one row per client site with a green, amber, red or
 * grey light, built from the engine's monitors, recent checks and open
 * incidents. Engine answers are cached briefly so the page stays quick.
 */
class MonitorBoard
{
    // Monitors whose failure means visitors cannot use the site.
    private const CRITICAL_KINDS = ['http', 'ssl', 'dns', 'form', 'submit'];

    public const OFFLINE_KEY = 'monitor-offline';

    public function __construct(private MaintenanceEngine $engine) {}

    /**
     * @param  Collection<int, ClientSite>  $sites
     * @return array{rows: list<array<string, mixed>>, error: string|null, offline: array<string, mixed>|null, alerts_to: list<string>|null}
     */
    public function rows(Collection $sites): array
    {
        try {
            $live = Cache::remember('monitor-board', (int) config('seo.monitor.board_cache_seconds', 60), fn () => $this->fetch($sites));
        } catch (EngineException $e) {
            return ['rows' => $sites->map(fn (ClientSite $s) => $this->row($s, null, []))->values()->all(), 'error' => $e->getMessage(), 'offline' => null, 'alerts_to' => null];
        }
        // Raised by the worker when this server itself cannot reach the
        // internet: one incident for all sites, with no website.
        $offline = collect($live['incidents'][''] ?? [])->firstWhere('dedup_key', self::OFFLINE_KEY);

        return [
            'rows' => self::sorted($sites->map(fn (ClientSite $s) => $this->row($s, $live['sites'][$s->engine_website_id] ?? null, $live['incidents'][$s->engine_website_id] ?? []))),
            'error' => null,
            'offline' => $offline ? ['title' => $offline['title'], 'opened_at' => $offline['opened_at']] : null,
            'alerts_to' => $live['alerts_to'],
        ];
    }

    /**
     * Problems first (red, amber), then fine, then not checked; by name within each.
     *
     * @param  Collection<int, array<string, mixed>>  $rows
     * @return list<array<string, mixed>>
     */
    private static function sorted(Collection $rows): array
    {
        $rank = ['red' => 0, 'amber' => 1, 'green' => 2, 'grey' => 3];

        return $rows->sortBy([
            fn ($a, $b) => $rank[$a['light']] <=> $rank[$b['light']],
            fn ($a, $b) => preg_replace('/^www\./', '', $a['host']) <=> preg_replace('/^www\./', '', $b['host']),
        ])->values()->all();
    }

    /** @return array{sites: array<string, mixed>, incidents: array<string, list<array<string, mixed>>>, alerts_to: list<string>} */
    private function fetch(Collection $sites): array
    {
        $out = [];
        foreach ($sites as $site) {
            $monitors = $this->engine->monitors($site->engine_website_id);
            $http = collect($monitors)->firstWhere('kind', 'http');
            $ssl = collect($monitors)->firstWhere('kind', 'ssl');
            $out[$site->engine_website_id] = [
                'monitors' => $monitors,
                'http_checks' => $http ? $this->engine->checks($http['id'], 200) : [],
                'ssl_check' => $ssl ? ($this->engine->checks($ssl['id'], 1)[0] ?? null) : null,
            ];
        }
        $incidents = [];
        foreach (['open', 'acknowledged'] as $status) {
            foreach ($this->engine->incidents($status) as $i) {
                $incidents[$i['website_id'] ?? ''][] = $i;
            }
        }

        // Who the engine really e-mails, not just what .env says.
        $alertsTo = collect($this->engine->alertChannels())
            ->filter(fn ($c) => ($c['kind'] ?? null) === 'email' && ($c['enabled'] ?? true))
            ->flatMap(fn ($c) => (array) ($c['config']['recipients'] ?? []))
            ->unique()->values()->all();

        return ['sites' => $out, 'incidents' => $incidents, 'alerts_to' => $alertsTo];
    }

    /**
     * @param  array<string, mixed>|null  $live
     * @param  list<array<string, mixed>>  $incidents
     * @return array<string, mixed>
     */
    public function row(ClientSite $site, ?array $live, array $incidents): array
    {
        $monitors = collect($live['monitors'] ?? []);
        $http = $monitors->firstWhere('kind', 'http');
        $uptime = self::uptime($live['http_checks'] ?? []);
        $lastHttp = ($live['http_checks'] ?? [])[0] ?? null;
        $sslDays = $live['ssl_check']['details']['days_remaining'] ?? null;

        return [
            'id' => $site->id,
            'host' => $site->host,
            'url' => $site->url,
            'client' => $site->client?->name,
            'plan' => $site->plan?->name,
            'status' => $site->status,
            'light' => $live === null ? 'grey' : self::light($site, $monitors, $incidents),
            'home' => $http ? [
                'state' => $http['state'],
                'since' => $http['last_state_change_at'] ?? null,
                'last_checked_at' => $http['last_checked_at'] ?? null,
                'latency_ms' => $lastHttp['latency_ms'] ?? null,
                'error' => $lastHttp && $lastHttp['outcome'] !== 'up' ? ($lastHttp['error'] ?? null) : null,
                'interval_seconds' => $http['interval_seconds'],
            ] : null,
            'uptime' => $uptime,
            'ssl_days' => is_numeric($sslDays) ? (int) $sslDays : null,
            'forms' => self::forms($monitors),
            'monitors' => $monitors->map(fn ($m) => [
                'kind' => $m['kind'],
                'name' => $m['name'],
                'state' => $m['enabled'] ? $m['state'] : 'off',
            ])->values()->all(),
            'incidents' => count($incidents),
            'link' => route('admin.sites.show', $site),
        ];
    }

    /**
     * The site's form checks in one line: how many, how many fail now
     * (including a first failing day, before it becomes an incident) and
     * when they last ran.
     *
     * @param  Collection<int, array<string, mixed>>  $monitors
     * @return array{count: int, failing: int, state: string, last_checked_at: string|null}|null
     */
    public static function forms(Collection $monitors): ?array
    {
        $forms = $monitors->whereIn('kind', ['form', 'submit'])->where('enabled', true);
        if ($forms->isEmpty()) {
            return null;
        }
        $failing = $forms->filter(fn ($m) => $m['state'] === 'down' || (int) ($m['consecutive_failures'] ?? 0) > 0)->count();
        $checked = $forms->pluck('last_checked_at')->filter()->sort()->last();

        return [
            'count' => $forms->count(),
            'failing' => $failing,
            'state' => $failing > 0 ? 'failing' : ($checked ? 'passed' : 'waiting'),
            'last_checked_at' => $checked,
        ];
    }

    /**
     * Share of recent home page checks that answered (slow counts as up),
     * over the last 24 hours or the checks available.
     *
     * @param  list<array<string, mixed>>  $checks  Newest first.
     * @return array{percent: float, checks: int, since: string}|null
     */
    public static function uptime(array $checks): ?array
    {
        $from = now()->subDay();
        $recent = array_values(array_filter($checks, fn ($c) => Carbon::parse($c['checked_at'])->gte($from)));
        if ($recent === []) {
            return null;
        }
        $up = count(array_filter($recent, fn ($c) => $c['outcome'] !== 'down'));

        return [
            'percent' => round($up * 100 / count($recent), 2),
            'checks' => count($recent),
            'since' => $recent[count($recent) - 1]['checked_at'],
        ];
    }

    /**
     * @param  Collection<int, array<string, mixed>>  $monitors
     * @param  list<array<string, mixed>>  $incidents
     */
    public static function light(ClientSite $site, Collection $monitors, array $incidents): string
    {
        if (! $site->watched() || $monitors->isEmpty()) {
            return 'grey';
        }
        $on = $monitors->where('enabled', true);
        if ($on->contains(fn ($m) => $m['state'] === 'down' && in_array($m['kind'], self::CRITICAL_KINDS, true))
            || collect($incidents)->contains('severity', 'critical')) {
            return 'red';
        }
        // A form that failed this morning: amber until a second day makes it an incident.
        if ($on->contains(fn ($m) => in_array($m['state'], ['down', 'degraded'], true))
            || $on->contains(fn ($m) => $m['kind'] === 'form' && (int) ($m['consecutive_failures'] ?? 0) > 0)
            || collect($incidents)->contains('severity', 'warning')) {
            return 'amber';
        }
        if ($on->every(fn ($m) => $m['state'] === 'unknown')) {
            return 'grey';
        }

        return 'green';
    }
}
