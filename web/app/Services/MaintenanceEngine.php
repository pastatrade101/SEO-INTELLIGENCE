<?php

namespace App\Services;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use Carbon\CarbonInterface;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Psr\Http\Message\RequestInterface;
use Psr\Http\Message\UriInterface;

/**
 * The Client Site Monitor's side of the SEO engine. Client sites live in
 * their own organization ("Maintenance clients"), apart from the public
 * check, so seo:prune and public checks of the same domain never touch them.
 */
class MaintenanceEngine
{
    private const ORG_KEY = 'monitor-engine.org';

    private const WORKSPACE_KEY = 'monitor-engine.workspace';

    // DNS answers watched for changes. TXT is left out: verification tokens
    // and SPF edits would raise a change every time.
    private const DNS_RECORDS = ['A', 'AAAA', 'NS', 'MX'];

    public function __construct(private SeoEngine $engine) {}

    /** The maintenance organization's id, created on first use. */
    public function orgId(): string
    {
        return Cache::rememberForever(self::ORG_KEY, function () {
            $slug = (string) config('seo.monitor.org_slug');
            $orgs = $this->engine->api('GET', '/orgs');
            foreach ($orgs['items'] ?? $orgs as $org) {
                if (($org['slug'] ?? null) === $slug) {
                    return (string) $org['id'];
                }
            }
            $org = $this->engine->api('POST', '/orgs', [
                'name' => (string) config('seo.monitor.org_name'),
                'slug' => $slug,
            ]);

            return (string) $org['id'];
        });
    }

    private function workspaceId(): string
    {
        return Cache::rememberForever(self::WORKSPACE_KEY, function () {
            $org = $this->orgId();
            $found = $this->engine->api('GET', "/orgs/$org/workspaces", null, ['limit' => 1]);
            $first = $found['items'][0]['id'] ?? null;

            return (string) ($first ?? $this->engine->api('POST', "/orgs/$org/workspaces", ['name' => 'Clients'])['id']);
        });
    }

    /** The client's engine client and project, created on first use. */
    public function ensureClient(Client $client): string
    {
        if ($client->engine_project_id) {
            return $client->engine_project_id;
        }
        $org = $this->orgId();
        $workspace = $this->workspaceId();
        $engineClient = $client->engine_client_id
            ?? (string) $this->engine->api('POST', "/orgs/$org/clients", ['workspace_id' => $workspace, 'name' => $client->name])['id'];
        $project = $this->engine->api('POST', "/orgs/$org/projects", [
            'workspace_id' => $workspace,
            'client_id' => $engineClient,
            'name' => $client->name,
        ]);
        $client->forceFill(['engine_client_id' => $engineClient, 'engine_project_id' => (string) $project['id']])->save();

        return $client->engine_project_id;
    }

    /**
     * Where a typed address really answers: follows redirects (public hosts
     * only) and returns the final origin, e.g. https://www.example.com.
     *
     * @return array{origin: string, host: string, domain: string}
     */
    public function locate(string $typed): array
    {
        $typed = trim($typed);
        if (! preg_match('~^https?://~i', $typed)) {
            $typed = 'https://'.$typed;
        }
        $parts = parse_url($typed);
        $host = strtolower(rtrim((string) ($parts['host'] ?? ''), '.'));
        if (! self::publicHost($host)) {
            throw new MonitorException('Enter a public website address, like example.com.');
        }
        $origin = ($parts['scheme'] ?? 'https').'://'.$host;

        try {
            $final = null;
            Http::timeout(15)->connectTimeout(8)
                ->withHeaders(['User-Agent' => 'SEOIntelligenceMonitor/1.0 (+https://seo.pastatrade101.com)'])
                ->withOptions([
                    'allow_redirects' => [
                        'max' => 5,
                        'protocols' => ['http', 'https'],
                        'on_redirect' => function (RequestInterface $req, $res, UriInterface $uri) {
                            if (! self::publicHost($uri->getHost())) {
                                throw new MonitorException('The site redirects to an address that is not public.');
                            }
                        },
                        'track_redirects' => true,
                    ],
                    'on_stats' => function ($stats) use (&$final) {
                        $final = (string) $stats->getEffectiveUri();
                    },
                ])
                ->get($origin.'/');
            if ($final) {
                $p = parse_url($final);
                if (! empty($p['host']) && self::publicHost($p['host'])) {
                    $host = strtolower($p['host']);
                    $origin = ($p['scheme'] ?? 'https').'://'.$host.(isset($p['port']) ? ':'.$p['port'] : '');
                }
            }
        } catch (ConnectionException) {
            // Not answering right now: watch the address as typed; the monitor will say it is down.
        }

        return ['origin' => $origin, 'host' => $host, 'domain' => preg_replace('/^www\./', '', $host)];
    }

    /** A host name that resolves only to public addresses. */
    public static function publicHost(string $host): bool
    {
        $host = strtolower(rtrim($host, '.'));
        if ($host === '' || ! str_contains($host, '.') || filter_var($host, FILTER_VALIDATE_IP)
            || ! preg_match('/^[a-z0-9.-]+$/', $host) || Str::endsWith($host, ['.local', '.localhost', '.internal', '.test'])) {
            return false;
        }
        $ips = gethostbynamel($host) ?: [];
        foreach ($ips as $ip) {
            if (! filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE)) {
                return false;
            }
        }

        return true;
    }

    /** The sitemap named in robots.txt on the same site, or /sitemap.xml. */
    private function sitemapUrl(string $origin, string $domain): string
    {
        try {
            $robots = Http::timeout(10)->connectTimeout(5)->withOptions(['allow_redirects' => false])->get($origin.'/robots.txt');
            if ($robots->successful() && preg_match_all('/^\s*sitemap:\s*(\S+)/mi', $robots->body(), $m)) {
                foreach ($m[1] as $url) {
                    $h = strtolower((string) parse_url($url, PHP_URL_HOST));
                    if ($h === $domain || Str::endsWith($h, '.'.$domain)) {
                        return $url;
                    }
                }
            }
        } catch (ConnectionException) {
        }

        return $origin.'/sitemap.xml';
    }

    /**
     * Adds a client site: the engine website in the maintenance
     * organization and its monitors (home page, certificate, DNS, robots.txt,
     * sitemap).
     *
     * @param  array{origin: string, host: string, domain: string}  $where
     * @return string The engine website id.
     */
    public function addSite(Client $client, ?MaintenancePlan $plan, array $where): string
    {
        $org = $this->orgId();
        $project = $this->ensureClient($client);
        ['origin' => $origin, 'host' => $host, 'domain' => $domain] = $where;

        $website = $this->engine->api('POST', "/orgs/$org/websites", [
            'project_id' => $project,
            'name' => $client->name.' · '.$domain,
            'primary_domain' => $domain,
            'industry' => 'other',
        ]);
        $id = (string) $website['id'];
        $this->engine->api('POST', "/orgs/$org/websites/$id/environments", [
            'name' => 'Production',
            'kind' => 'production',
            'base_url' => $origin,
        ]);

        $every = (array) config('seo.monitor.intervals');
        $monitors = [
            ['kind' => 'http', 'name' => 'Home page', 'target' => $origin.'/', 'interval_seconds' => $plan?->http_interval_seconds ?? 300, 'config' => ['slow_ms' => 5000]],
            ['kind' => 'ssl', 'name' => 'Certificate', 'target' => $host, 'interval_seconds' => (int) $every['ssl']],
            ['kind' => 'dns', 'name' => 'DNS', 'target' => $domain, 'interval_seconds' => (int) $every['dns'], 'config' => ['record_types' => self::DNS_RECORDS]],
            ['kind' => 'robots', 'name' => 'robots.txt', 'target' => $origin.'/robots.txt', 'interval_seconds' => (int) $every['robots']],
            ['kind' => 'sitemap', 'name' => 'Sitemap', 'target' => $this->sitemapUrl($origin, $domain), 'interval_seconds' => (int) $every['sitemap']],
        ];
        foreach ($monitors as $m) {
            $this->engine->api('POST', "/orgs/$org/websites/$id/monitors", $m + ['failure_threshold' => 2]);
        }

        return $id;
    }

    /** @return list<array<string, mixed>> */
    public function monitors(string $websiteId): array
    {
        $org = $this->orgId();

        return array_values($this->engine->api('GET', "/orgs/$org/websites/$websiteId/monitors"));
    }

    /** @return list<array<string, mixed>> The newest checks first. */
    public function checks(string $monitorId, int $limit = 50): array
    {
        $org = $this->orgId();

        return $this->engine->api('GET', "/orgs/$org/monitors/$monitorId/checks", null, ['limit' => $limit])['items'] ?? [];
    }

    /**
     * A monitor's checks from $since until now, newest first, page by page
     * (at most $maxPages pages of 200).
     *
     * @return list<array<string, mixed>>
     */
    public function checksSince(string $monitorId, CarbonInterface $since, int $maxPages = 60): array
    {
        $org = $this->orgId();
        $out = [];
        $cursor = null;
        for ($page = 0; $page < $maxPages; $page++) {
            $res = $this->engine->api('GET', "/orgs/$org/monitors/$monitorId/checks", null, array_filter(['limit' => 200, 'cursor' => $cursor]));
            foreach ($res['items'] ?? [] as $c) {
                if (Carbon::parse($c['checked_at'])->lt($since)) {
                    return $out;
                }
                $out[] = $c;
            }
            $cursor = $res['next_cursor'] ?? null;
            if (! $cursor) {
                break;
            }
        }

        return $out;
    }

    /**
     * Starts a crawl of a client site with at most $maxPages pages, or
     * returns the one already running.
     *
     * @return array<string, mixed>
     */
    public function startCrawl(string $websiteId, int $maxPages): array
    {
        $org = $this->orgId();
        $website = $this->engine->api('GET', "/orgs/$org/websites/$websiteId");
        // The engine replaces crawl_config as a whole: keep the stored values.
        $config = ['max_pages' => $maxPages] + (array) ($website['crawl_config'] ?? []);
        if ((int) ($website['crawl_config']['max_pages'] ?? 0) !== $maxPages) {
            $this->engine->api('PATCH', "/orgs/$org/websites/$websiteId", ['crawl_config' => $config]);
        }
        try {
            return $this->engine->api('POST', "/orgs/$org/websites/$websiteId/crawls");
        } catch (EngineException $e) {
            if ($e->getCode() !== 409) {
                throw $e;
            }
            foreach ($this->crawls($websiteId) as $c) {
                if (in_array($c['status'], ['queued', 'running', 'paused'], true)) {
                    return $c;
                }
            }
            throw $e;
        }
    }

    /** @return list<array<string, mixed>> The newest first. */
    public function crawls(string $websiteId): array
    {
        $org = $this->orgId();
        $items = $this->engine->api('GET', "/orgs/$org/websites/$websiteId/crawls", null, ['limit' => 200])['items'] ?? [];
        usort($items, fn ($a, $b) => strcmp((string) ($b['created_at'] ?? ''), (string) ($a['created_at'] ?? '')));

        return $items;
    }

    /** @return array<string, mixed> */
    public function crawl(string $crawlId): array
    {
        $org = $this->orgId();

        return $this->engine->api('GET', "/orgs/$org/crawls/$crawlId");
    }

    /** The engine's full report of a client site (its latest analysed crawl). @return array<string, mixed> */
    public function siteReport(string $websiteId): array
    {
        $org = $this->orgId();

        return $this->engine->api('GET', "/orgs/$org/websites/$websiteId/report/full");
    }

    /**
     * @param  'open'|'acknowledged'|'resolved'|null  $status
     * @return list<array<string, mixed>>
     */
    public function incidents(?string $status = null, ?string $websiteId = null, int $limit = 100): array
    {
        $org = $this->orgId();

        return $this->engine->api('GET', "/orgs/$org/incidents", null, array_filter([
            'status' => $status,
            'website_id' => $websiteId,
            'limit' => $limit,
        ]))['items'] ?? [];
    }

    public function acknowledge(string $incidentId): void
    {
        $org = $this->orgId();
        $this->engine->api('POST', "/orgs/$org/incidents/$incidentId/acknowledge");
    }

    public function resolveIncident(string $incidentId, string $note): void
    {
        $org = $this->orgId();
        $this->engine->api('POST', "/orgs/$org/incidents/$incidentId/resolve", ['note' => $note]);
    }

    /** Switches every monitor of a site on or off (paused and cancelled sites). */
    public function setWatching(ClientSite $site, bool $on): void
    {
        $org = $this->orgId();
        foreach ($this->monitors($site->engine_website_id) as $m) {
            if ((bool) $m['enabled'] !== $on) {
                $this->engine->api('PATCH', "/orgs/$org/monitors/{$m['id']}", ['enabled' => $on]);
            }
        }
    }

    /** Applies a plan's home page interval to the site's http monitors. */
    public function applyPlan(ClientSite $site, ?MaintenancePlan $plan): void
    {
        $org = $this->orgId();
        $seconds = $plan?->http_interval_seconds ?? 300;
        foreach ($this->monitors($site->engine_website_id) as $m) {
            if ($m['kind'] === 'http' && (int) $m['interval_seconds'] !== $seconds) {
                $this->engine->api('PATCH', "/orgs/$org/monitors/{$m['id']}", ['interval_seconds' => $seconds]);
            }
        }
    }

    /**
     * Watches a form or booking widget once a day (passive: nothing is
     * submitted). Two failing days in a row raise a critical incident.
     *
     * @param  array{name: string, page: string, selector?: string|null, fields?: list<string>, script?: string|null, skip_action?: bool}  $f
     * @return array<string, mixed> The engine monitor.
     */
    public function addFormMonitor(ClientSite $site, array $f): array
    {
        $org = $this->orgId();
        $config = array_filter([
            'selector' => $f['selector'] ?? null,
            'fields' => array_values($f['fields'] ?? []),
            'script' => $f['script'] ?? null,
            'skip_action' => (bool) ($f['skip_action'] ?? false),
        ], fn ($v) => $v !== null && $v !== [] && $v !== false);

        return $this->engine->api('POST', "/orgs/$org/websites/{$site->engine_website_id}/monitors", [
            'kind' => 'form',
            'name' => $f['name'],
            'target' => $f['page'],
            'config' => (object) $config,
            'interval_seconds' => 86400,
            'failure_threshold' => 2,
            'first_check_at' => self::nextFormCheck()->utc()->toIso8601ZuluString(),
        ]);
    }

    /**
     * Sends a clearly labelled test message through a client's form every
     * week and waits for the site's confirmation e-mail in the monitor inbox.
     * Only for clients who agreed in writing: the consent goes with the check.
     *
     * @param  array{name: string, target: string, page?: ?string, format: string, fields: array<string, string>, agreed_by: string, agreed_on: string, how?: ?string}  $t
     * @return array<string, mixed>
     */
    public function addTestMessage(ClientSite $site, array $t): array
    {
        $org = $this->orgId();
        $config = array_filter([
            'page' => $t['page'] ?? null,
            'format' => $t['format'],
            'fields' => (object) $t['fields'],
            'consent' => array_filter([
                'agreed_by' => $t['agreed_by'],
                'agreed_on' => $t['agreed_on'],
                'how' => $t['how'] ?? null,
            ], fn ($v) => filled($v)),
        ], fn ($v) => $v !== null && $v !== '');

        return $this->engine->api('POST', "/orgs/$org/websites/{$site->engine_website_id}/monitors", [
            'kind' => 'submit',
            'name' => $t['name'],
            'target' => $t['target'],
            'config' => $config,
            'interval_seconds' => 7 * 86400,
            'failure_threshold' => 1,
            'first_check_at' => self::nextTestMessage()->utc()->toIso8601ZuluString(),
        ]);
    }

    /** The next weekly test-message slot (Tuesday 10:00 local by default). */
    public static function nextTestMessage(?CarbonInterface $now = null): Carbon
    {
        $now = Carbon::parse($now ?? now())->setTimezone(Renewals::tz());
        [$h, $m] = array_map('intval', explode(':', (string) config('seo.monitor.form_test_at', '10:00')) + [1 => 0]);
        $day = (string) config('seo.monitor.form_test_day', 'tuesday');
        $at = $now->copy()->setTime($h, $m);
        if (strtolower($at->format('l')) !== strtolower($day) || $at->lte($now->copy()->addMinutes(5))) {
            $at = $now->copy()->next($day)->setTime($h, $m);
        }

        return $at;
    }

    /** The next local form-check time (06:00 by default) plus a few random minutes. */
    public static function nextFormCheck(?CarbonInterface $now = null): Carbon
    {
        $now = Carbon::parse($now ?? now())->setTimezone(Renewals::tz());
        [$h, $m] = array_map('intval', explode(':', (string) config('seo.monitor.form_check_at', '06:00')) + [1 => 0]);
        $at = $now->copy()->setTime($h, $m)->addSeconds(random_int(0, max(0, (int) config('seo.monitor.form_spread_minutes', 10)) * 60));
        if ($at->lte($now->copy()->addMinutes(5))) {
            $at->addDay();
        }

        return $at;
    }

    /**
     * Deletes one of the site's monitors (only one that belongs to the site);
     * answers the deleted monitor, or null when the site has no such monitor.
     *
     * @return array<string, mixed>|null
     */
    public function removeMonitor(ClientSite $site, string $monitorId): ?array
    {
        $org = $this->orgId();
        $monitor = collect($this->monitors($site->engine_website_id))->firstWhere('id', $monitorId);
        if ($monitor === null) {
            return null;
        }
        $this->engine->api('DELETE', "/orgs/$org/monitors/$monitorId");

        return $monitor;
    }

    /** Deletes the engine website with its monitors and history. */
    public function removeSite(ClientSite $site): void
    {
        $org = $this->orgId();
        try {
            $this->engine->api('DELETE', "/orgs/$org/websites/{$site->engine_website_id}");
        } catch (EngineException $e) {
            if ($e->getCode() !== 404) {
                throw $e;
            }
        }
    }

    /**
     * The e-mail channel that sends alerts to the admin, created when
     * missing. Returns null when no alert address is set.
     *
     * @return array<string, mixed>|null
     */
    public function ensureAlertChannel(): ?array
    {
        $to = strtolower(trim((string) config('seo.monitor.alert_email')));
        if ($to === '') {
            return null;
        }
        $org = $this->orgId();
        foreach ($this->engine->api('GET', "/orgs/$org/notification-channels") as $c) {
            if (($c['kind'] ?? null) === 'email' && in_array($to, array_map('strtolower', (array) ($c['config']['recipients'] ?? [])), true)) {
                return $c;
            }
        }

        return $this->engine->api('POST', "/orgs/$org/notification-channels", [
            'name' => 'Admin e-mail',
            'kind' => 'email',
            'recipients' => [$to],
            'min_severity' => 'warning',
            'remind_after_minutes' => 60,
        ]);
    }

    /** @return list<array<string, mixed>> */
    public function alertChannels(): array
    {
        $org = $this->orgId();

        return array_values($this->engine->api('GET', "/orgs/$org/notification-channels"));
    }

    /** Forgets cached engine answers after a change, so the board shows it at once. */
    public static function forgetBoard(): void
    {
        Cache::forget('monitor-board');
    }
}
