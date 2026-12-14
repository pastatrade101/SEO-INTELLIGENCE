<?php

namespace App\Console\Commands;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use App\Services\MonitorException;
use Illuminate\Console\Command;

/** Adds a client site from the command line (the same as "Add a site" on /admin/sites). */
class MonitorAddSite extends Command
{
    protected $signature = 'monitor:add-site {url : The site, e.g. example.com} {--client= : Client name (created when new)} {--plan=basic : Plan code} {--status=active : trial, active, paused or cancelled}';

    protected $description = 'Watch a client website: home page, certificate, DNS, robots.txt and sitemap';

    public function handle(MaintenanceEngine $engine): int
    {
        $name = trim((string) $this->option('client'));
        $status = (string) $this->option('status');
        if ($name === '' || ! in_array($status, ClientSite::STATUSES, true)) {
            $this->error('Give --client="Name" and a valid --status.');

            return self::INVALID;
        }
        $plan = MaintenancePlan::where('code', $this->option('plan'))->first();
        if (! $plan) {
            $this->error('No plan with code '.$this->option('plan').'.');

            return self::INVALID;
        }

        try {
            $where = $engine->locate((string) $this->argument('url'));
            if (ClientSite::whereIn('host', [$where['host'], $where['domain'], 'www.'.$where['domain']])->exists()) {
                $this->warn("{$where['domain']} is already watched.");

                return self::SUCCESS;
            }
            $client = Client::firstOrCreate(['name' => $name]);
            $id = $engine->addSite($client, $plan, $where);
        } catch (MonitorException|EngineException $e) {
            $this->error($e->getMessage());

            return self::FAILURE;
        }
        $site = new ClientSite(['plan_id' => $plan->id, 'status' => $status, 'started_on' => now()->toDateString()]);
        $site->forceFill(['client_id' => $client->id, 'url' => $where['origin'], 'host' => $where['host'], 'engine_website_id' => $id])->save();
        if (! $site->watched()) {
            $engine->setWatching($site, false);
        }
        MaintenanceEngine::forgetBoard();
        $this->info("Watching {$where['origin']} for {$client->name} on {$plan->name}.");

        return self::SUCCESS;
    }
}
