<?php

namespace App\Console\Commands;

use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use Illuminate\Console\Command;

/** Creates the maintenance organization on the engine and the admin's alert e-mail channel. */
class MonitorSetup extends Command
{
    protected $signature = 'monitor:setup';

    protected $description = 'Set up the Client Site Monitor on the engine: its own organization and the alert e-mail channel';

    public function handle(MaintenanceEngine $engine): int
    {
        try {
            $org = $engine->orgId();
            $this->info('Maintenance organization: '.config('seo.monitor.org_slug')." ($org)");
        } catch (EngineException $e) {
            $this->error($e->getMessage());

            return self::FAILURE;
        }
        try {
            $channel = $engine->ensureAlertChannel();
        } catch (EngineException $e) {
            // The engine refuses an e-mail channel until it can send e-mail.
            $this->warn('No alert channel yet: '.$e->getMessage());
            $this->line('Set SEO_SMTP_URL and SEO_SMTP_FROM for the engine (deployment/.env), restart it, then run this again. Sites can be added meanwhile.');

            return self::SUCCESS;
        }
        if ($channel === null) {
            $this->warn('No alert channel: set SEO_MONITOR_ALERT_EMAIL in .env, then run this again.');
        } else {
            $this->info('Alerts are e-mailed to '.implode(', ', (array) ($channel['config']['recipients'] ?? [])).' (warning and critical).');
        }

        return self::SUCCESS;
    }
}
