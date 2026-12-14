<?php

namespace App\Services;

use App\Models\ClientSite;
use App\Models\MonitorDaily;
use Carbon\CarbonInterface;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Str;

/**
 * Writes monitor_daily: each monitor's checks per finished local day, with
 * up, degraded and down counts, minutes down and response times. Catches up
 * on every day missed since the last run (at most 89 days back, which the
 * engine still keeps); a day with no checks gets a row with zero checks.
 */
class MonitorRollup
{
    private const MAX_DAYS_BACK = 89;

    public function __construct(private readonly MaintenanceEngine $engine) {}

    /** @return array{rows: int, errors: int} */
    public function run(?CarbonInterface $now = null, ?ClientSite $only = null): array
    {
        $now = ($now ?? now())->copy()->setTimezone(Renewals::tz());
        $done = ['rows' => 0, 'errors' => 0];
        $sites = $only ? collect([$only]) : ClientSite::all();
        foreach ($sites as $site) {
            try {
                foreach ($this->engine->monitors($site->engine_website_id) as $m) {
                    $done['rows'] += $this->monitor($site, $m, $now);
                }
            } catch (\Throwable $e) {
                $done['errors']++;
                Log::warning('Monitor roll-up failed', ['site' => $site->id, 'error' => $e->getMessage()]);
            }
        }

        return $done;
    }

    /** @param array<string, mixed> $m */
    private function monitor(ClientSite $site, array $m, Carbon $now): int
    {
        $tz = $now->getTimezone();
        $today = $now->copy()->startOfDay();
        $last = MonitorDaily::where('monitor_id', $m['id'])->max('day');
        $from = $last
            ? Carbon::parse($last, $tz)->addDay()
            : Carbon::parse((string) ($m['created_at'] ?? $now), 'UTC')->setTimezone($tz)->startOfDay();
        $from = $from->max($today->copy()->subDays(self::MAX_DAYS_BACK));
        if ($from->gte($today)) {
            return 0;
        }

        // Checks from the first missing day until now, oldest first. A down
        // check counts as down until the next check (at most two intervals).
        $checks = array_reverse($this->engine->checksSince((string) $m['id'], $from->copy()->utc()));
        $interval = max(30, (int) ($m['interval_seconds'] ?? 300));
        $byDay = [];
        foreach ($checks as $i => $c) {
            $at = Carbon::parse($c['checked_at'])->setTimezone($tz);
            $next = isset($checks[$i + 1]) ? Carbon::parse($checks[$i + 1]['checked_at']) : $now;
            $c['_down_seconds'] = $c['outcome'] === 'down'
                ? min(max(0, $next->getTimestamp() - $at->getTimestamp()), $interval * 2)
                : 0;
            $byDay[$at->toDateString()][] = $c;
        }

        $rows = 0;
        for ($day = $from->copy(); $day->lt($today); $day->addDay()) {
            $list = $byDay[$day->toDateString()] ?? [];
            $outcomes = array_count_values(array_column($list, 'outcome'));
            $lat = $m['kind'] === 'http'
                ? array_values(array_filter(array_column($list, 'latency_ms'), fn ($v) => $v !== null))
                : [];
            sort($lat);
            $failed = array_values(array_filter($list, fn ($c) => $c['outcome'] !== 'up'));
            $note = $failed ? Str::limit((string) ($failed[count($failed) - 1]['error'] ?? ''), 290) : null;
            MonitorDaily::updateOrCreate(
                ['monitor_id' => $m['id'], 'day' => $day->toDateString()],
                [
                    'client_site_id' => $site->id,
                    'kind' => $m['kind'],
                    'checks' => count($list),
                    'up' => $outcomes['up'] ?? 0,
                    'degraded' => $outcomes['degraded'] ?? 0,
                    'down' => $outcomes['down'] ?? 0,
                    'downtime_minutes' => (int) round(min(1440 * 60, array_sum(array_column($list, '_down_seconds'))) / 60),
                    'latency_avg_ms' => $lat ? (int) round(array_sum($lat) / count($lat)) : null,
                    'latency_p50_ms' => $lat ? (int) self::percentile($lat, 0.5) : null,
                    'latency_p95_ms' => $lat ? (int) self::percentile($lat, 0.95) : null,
                    'note' => $note === '' ? null : $note,
                ],
            );
            $rows++;
        }

        return $rows;
    }

    /** @param list<int|float> $sorted ascending */
    public static function percentile(array $sorted, float $p): float
    {
        $i = max(0, (int) ceil($p * count($sorted)) - 1);

        return (float) $sorted[min($i, count($sorted) - 1)];
    }
}
