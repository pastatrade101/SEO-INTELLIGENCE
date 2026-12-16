<?php

namespace App\Assistant;

use App\Models\Scan;
use App\Services\AppSettings;
use App\Services\CheckAlerts;
use App\Services\EngineException;
use App\Services\SeoEngine;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\RateLimiter;
use Throwable;

/**
 * The free SEO check the assistant starts from a chat: the same check as the
 * public form (smallest page limit, no JavaScript), at most a few per number
 * per day. When it cannot start (checks paused, the limit, an engine fault,
 * or someone else checking that site right now), the chat simply goes on and
 * Pastory looks at the site in person.
 */
class SiteChecks
{
    public function __construct(
        private readonly SeoEngine $engine,
        private readonly AppSettings $settings,
        private readonly CheckAlerts $alerts,
    ) {}

    public function start(string $origin, string $host, string $phone): ?Scan
    {
        if ($this->settings->pauseMessage() !== null) {
            return null;
        }
        $key = 'whatsapp-assistant-checks:'.$phone;
        $max = max(1, (int) config('whatsapp_assistant.checks_per_day', 2));
        if (RateLimiter::tooManyAttempts($key, $max)) {
            return null;
        }
        try {
            $maxPages = $this->settings->pageLimits()[0];
            [$website, $crawl] = $this->engine->startCheck($origin, $host, $maxPages, false);
            $scan = Scan::firstOrCreate(['crawl_id' => $crawl['id']], [
                'url' => $origin,
                'host' => $host,
                'max_pages' => $maxPages,
                'website_id' => $website['id'],
                'status' => 'running',
                'intent' => 'own_site',
            ]);
        } catch (EngineException $e) {
            Log::info('whatsapp assistant: the check could not start', ['host' => $host, 'error' => mb_substr($e->getMessage(), 0, 200)]);

            return null;
        } catch (Throwable $e) {
            Log::warning('whatsapp assistant: the check failed to start', ['host' => $host, 'error' => mb_substr($e->getMessage(), 0, 200)]);

            return null;
        }
        // A check someone else started: theirs to see, not linked in this chat.
        if (! $scan->wasRecentlyCreated) {
            return null;
        }
        RateLimiter::hit($key, 86400);
        $this->alerts->started($scan);

        return $scan;
    }
}
