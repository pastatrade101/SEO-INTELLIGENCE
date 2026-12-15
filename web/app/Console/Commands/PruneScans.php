<?php

namespace App\Console\Commands;

use App\Models\CheckLog;
use App\Models\Scan;
use App\Services\AppSettings;
use App\Services\EngineException;
use App\Services\ScanTracker;
use App\Services\SeoEngine;
use Illuminate\Console\Command;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;

/**
 * The app is public and keeps reports briefly: a check, its report and
 * everything the engine stored for the site are deleted the keep time after
 * the check finished (the admin setting, else seo.keep_hours). The check log
 * (address, the visitor's answer, how it ended) goes after
 * seo.check_log_months. Runs every hour in the web container (see
 * deployment/docker/web-entrypoint.sh). Prints counts only, never addresses.
 */
class PruneScans extends Command
{
    protected $signature = 'seo:prune';

    protected $description = 'Delete checks, and the engine data for their sites, once they are past the keep time';

    public function handle(SeoEngine $engine, AppSettings $settings, ScanTracker $tracker): int
    {
        $months = (int) config('seo.check_log_months');
        if ($months > 0) {
            $old = CheckLog::query()->where('created_at', '<', now()->subMonths($months))->delete();
            $this->info("Removed $old check log entries older than $months months.");
        }

        $hours = $settings->keepHours();
        if ($hours <= 0) {
            $this->info('Deletion is off (the keep time is 0 hours).');

            return self::SUCCESS;
        }

        $deleted = 0;
        $sites = 0;
        $busy = 0;
        $failed = 0;
        $groups = Scan::query()->get(['id', 'website_id', 'status', 'finished_at', 'created_at'])->groupBy('website_id');
        foreach ($groups as $websiteId => $scans) {
            // Checks of the same site share the engine's data, so it goes
            // only when the last of them is past the keep time.
            if (! $scans->every(fn (Scan $s) => self::expired($s, $hours))) {
                continue;
            }
            // A check whose visitor left before it ended: ask the engine how
            // it ended first, so the check log keeps the result.
            foreach ($scans as $scan) {
                if (! $scan->isFinished()) {
                    try {
                        $tracker->refresh(Scan::find($scan->id) ?? $scan);
                    } catch (EngineException) {
                        // Deleted as before; the log keeps the last known state.
                    }
                }
            }
            try {
                $result = $engine->deleteWebsite((string) $websiteId);
            } catch (EngineException $e) {
                $failed++;
                report($e);

                continue;
            }
            if ($result === 'busy') {
                $busy++;

                continue;
            }
            $deleted += Scan::query()->whereIn('id', $scans->pluck('id'))->delete();
            $sites++;
        }

        $cache = $this->pruneCache();
        $this->info("Deleted $deleted checks of $sites sites; $busy sites still busy, $failed failed; $cache expired cache entries removed.");

        return $failed > 0 ? self::FAILURE : self::SUCCESS;
    }

    /**
     * Past the keep time since it finished. A check whose end this app never
     * saw (the visitor left) counts from its start plus the longest a check
     * can run, with half an hour for the analysis.
     */
    public static function expired(Scan $scan, int $hours): bool
    {
        $cutoff = Carbon::now()->subHours($hours);
        if ($scan->finished_at !== null) {
            return $scan->finished_at->lte($cutoff);
        }

        return $scan->created_at !== null
            && $scan->created_at->lte($cutoff->subMinutes((int) config('seo.max_crawl_minutes') + 30));
    }

    /** The database cache only drops expired rows when they are read. */
    private function pruneCache(): int
    {
        if (config('cache.default') !== 'database') {
            return 0;
        }
        $store = config('cache.stores.database');
        $connection = DB::connection($store['connection'] ?? null);
        $removed = $connection->table($store['table'] ?? 'cache')->where('expiration', '<=', time())->delete();
        $connection->table($store['lock_table'] ?? 'cache_locks')->where('expiration', '<=', time())->delete();

        return $removed;
    }
}
