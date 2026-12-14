<?php

namespace App\Services;

use App\Models\Scan;
use App\Support\ReportView;
use App\Support\ScanProgress;

/**
 * Keeps a scan row in step with its crawl on the engine: saves how a check
 * ended, asks the engine about a check this app still sees running, and
 * stops one. Used by the public progress page and by the admin area.
 */
class ScanTracker
{
    public function __construct(private readonly SeoEngine $engine) {}

    /**
     * Saves how a check ended, with the verdict and counts the lists show.
     *
     * @param  array<string, mixed>  $progress  from ScanProgress::from()
     */
    public function finish(Scan $scan, array $progress): void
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

    /**
     * Asks the engine about a check this app still sees running (its visitor
     * may have left before it ended) and saves the end once it has ended.
     *
     * @throws EngineException
     */
    public function refresh(Scan $scan): void
    {
        if ($scan->isFinished()) {
            return;
        }
        $progress = ScanProgress::from($this->engine->crawl($scan->crawl_id), [], $scan->host);
        if (! self::stillRunning($progress)) {
            $this->finish($scan, $progress);
        }
    }

    /**
     * Stops a check. The engine drops pages and link checks in flight and
     * skips the analysis, so the check ends within about a second whatever
     * phase it is in; the scan is marked stopped here straight away.
     *
     * @return string|null the engine's error, or null once the check is over
     */
    public function stop(Scan $scan): ?string
    {
        if ($scan->isFinished()) {
            return null;
        }
        try {
            $this->engine->cancelCrawl($scan->crawl_id);
        } catch (EngineException $e) {
            // The engine refuses a check that already ended (finished, failed
            // or stopped elsewhere): save how it ended instead of an error.
            try {
                $this->refresh($scan);
            } catch (EngineException) {
                // Fall through to the original error.
            }

            return $scan->isFinished() ? null : $e->getMessage();
        }
        $scan->status = 'cancelled';
        $scan->error = null;
        $scan->finished_at = now();
        $scan->save();

        return null;
    }

    /**
     * Brings the checks this app still sees running up to date, oldest first.
     * Stops at the first engine error, so an engine that is down costs one
     * timeout, not one per check.
     */
    public function refreshRunning(int $limit = 25): void
    {
        $running = Scan::query()->where('status', 'running')->oldest()->limit($limit)->get();
        foreach ($running as $scan) {
            try {
                $this->refresh($scan);
            } catch (EngineException) {
                return;
            }
        }
    }

    /** @param  array<string, mixed>  $progress */
    public static function stillRunning(array $progress): bool
    {
        return $progress['state'] === 'running' || $progress['state'] === 'paused';
    }
}
