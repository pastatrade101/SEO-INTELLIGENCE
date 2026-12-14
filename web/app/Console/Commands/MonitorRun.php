<?php

namespace App\Console\Commands;

use App\Services\MonitorRollup;
use App\Services\MonthlyReports;
use App\Services\Renewals;
use Illuminate\Console\Command;

/**
 * The client site monitor's hourly work, run by the web container's loop
 * (deployment/docker/web-entrypoint.sh). Every step catches up on what it
 * missed, so an hour or a day without it loses nothing:
 *
 *  - rollup: writes yesterday's (and any missed day's) monitor_daily rows;
 *  - renewals: refreshes SSL and domain dates, sends due reminders (from 08:00 local);
 *  - reports: on the 1st-3rd starts last month's reports, builds those whose
 *    crawl is done, and e-mails the admin once a month's reports are ready.
 *
 * Prints counts only.
 */
class MonitorRun extends Command
{
    protected $signature = 'monitor:run {--step=* : Only these steps: rollup, renewals, reports}';

    protected $description = 'Client site monitor: daily roll-ups, renewal reminders and monthly reports';

    public function handle(MonitorRollup $rollup, Renewals $renewals, MonthlyReports $reports): int
    {
        $steps = $this->option('step') ?: ['rollup', 'renewals', 'reports'];
        $failed = false;
        $run = function (string $name, callable $work) use ($steps, &$failed) {
            if (! in_array($name, $steps, true)) {
                return;
            }
            try {
                $this->line("$name: ".$work());
            } catch (\Throwable $e) {
                $failed = true;
                $this->error("$name failed: ".$e->getMessage());
                report($e);
            }
        };

        $run('rollup', function () use ($rollup) {
            $r = $rollup->run();

            return "{$r['rows']} daily rows written".($r['errors'] ? ", {$r['errors']} sites failed" : '');
        });
        $run('renewals', function () use ($renewals) {
            $r = $renewals->refresh();
            $sent = $renewals->remind();

            return "{$r['domain']} domains and {$r['ssl']} certificates looked up, $sent reminders sent".($r['errors'] ? ", {$r['errors']} sites failed" : '');
        });
        $run('reports', function () use ($reports) {
            $started = $reports->startDue();
            $built = $reports->advance();
            $mailed = $reports->notifyReady();

            return "$started started, $built built, $mailed notices sent";
        });

        return $failed ? self::FAILURE : self::SUCCESS;
    }
}
