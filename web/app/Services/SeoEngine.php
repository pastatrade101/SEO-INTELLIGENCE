<?php

namespace App\Services;

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\PendingRequest;
use Illuminate\Http\Client\Response;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;

/**
 * Client for the Rust SEO engine's API (seo-api). Laravel signs in with one
 * service account (config/seo.php) and keeps the session token in the cache.
 * The engine does all crawling and analysis; this class only asks for it.
 */
class SeoEngine
{
    private const TOKEN_KEY = 'seo-engine.token';

    /** @param array<string, mixed> $config */
    public function __construct(private readonly array $config) {}

    private function http(): PendingRequest
    {
        return Http::baseUrl(rtrim((string) $this->config['api_url'], '/').'/api/v1')
            ->acceptJson()
            ->timeout(30)
            ->connectTimeout(5);
    }

    private function token(bool $fresh = false): string
    {
        if ($fresh) {
            Cache::forget(self::TOKEN_KEY);
        }

        return Cache::remember(self::TOKEN_KEY, now()->addMinutes(50), function () {
            if (blank($this->config['email']) || blank($this->config['password'])) {
                throw new EngineException('Set SEO_API_EMAIL and SEO_API_PASSWORD in .env so the app can sign in to the SEO engine.');
            }
            $res = $this->send(fn () => $this->http()->post('/auth/login', [
                'email' => $this->config['email'],
                'password' => $this->config['password'],
            ]));
            if (! $res->successful()) {
                throw new EngineException('The SEO engine refused the sign-in. Check SEO_API_EMAIL and SEO_API_PASSWORD.');
            }

            return (string) $res->json('token');
        });
    }

    /** @param callable(): Response $request */
    private function send(callable $request): Response
    {
        try {
            return $request();
        } catch (ConnectionException $e) {
            throw new EngineException(
                'The SEO engine is not reachable at '.$this->config['api_url'].'. Start seo-api and try again.',
                0,
                $e
            );
        }
    }

    /**
     * One API call; signs in again once if the session has expired.
     *
     * @param  array<string, mixed>|null  $body
     * @param  array<string, mixed>  $query
     */
    private function call(string $method, string $path, ?array $body = null, array $query = []): Response
    {
        $go = function (string $token) use ($method, $path, $body, $query) {
            $req = $this->http()->withToken($token);
            $options = ['query' => $query];
            if ($body !== null) {
                $options['json'] = $body;
            }

            return $this->send(fn () => $req->send($method, $path, $options));
        };
        $res = $go($this->token());
        if ($res->status() === 401) {
            $res = $go($this->token(true));
        }

        return $res;
    }

    /** @return array<string, mixed> */
    private function ok(Response $res): array
    {
        if ($res->successful()) {
            return $res->json() ?? [];
        }
        $message = $res->json('error.message') ?? $res->body();
        throw new EngineException('The SEO engine answered '.$res->status().': '.$message, $res->status());
    }

    /**
     * One engine API call for other services (the client site monitor);
     * answers the decoded JSON or throws EngineException.
     *
     * @param  array<string, mixed>|null  $body
     * @param  array<string, mixed>  $query
     * @return array<string, mixed>
     */
    public function api(string $method, string $path, ?array $body = null, array $query = []): array
    {
        return $this->ok($this->call($method, $path, $body, $query));
    }

    /** The public check's organization: the first one that is not the client-site monitor's. */
    public function orgId(): string
    {
        if (filled($this->config['org_id'])) {
            return (string) $this->config['org_id'];
        }

        return Cache::rememberForever('seo-engine.org', function () {
            $orgs = $this->ok($this->call('GET', '/orgs'));
            $monitorSlug = (string) config('seo.monitor.org_slug');
            $first = collect($orgs['items'] ?? $orgs)
                ->first(fn ($o) => ($o['slug'] ?? null) !== $monitorSlug)['id'] ?? null;
            if (! $first) {
                throw new EngineException('The service account is not a member of any organization on the SEO engine.');
            }

            return (string) $first;
        });
    }

    public function projectId(): string
    {
        if (filled($this->config['project_id'])) {
            return (string) $this->config['project_id'];
        }

        return Cache::rememberForever('seo-engine.project', function () {
            $org = $this->orgId();
            $projects = $this->ok($this->call('GET', "/orgs/$org/projects", null, ['limit' => 200]));
            foreach ($projects['items'] ?? [] as $p) {
                if (empty($p['archived_at']) && empty($p['emergency_stop'])) {
                    return (string) $p['id'];
                }
            }
            throw new EngineException('Create a project on the SEO engine first; new websites are added to it.');
        });
    }

    /**
     * The engine's website for this host, created on first use. Every scan
     * sets the page limit and the number of parallel requests; the website's
     * other crawl settings are kept.
     *
     * @return array<string, mixed>
     */
    public function websiteFor(string $origin, string $host, int $maxPages, ?bool $renderJavascript = null): array
    {
        $org = $this->orgId();
        $bare = preg_replace('/^www\./i', '', $host);
        $parallel = max(1, min(16, (int) ($this->config['parallel_requests'] ?? 4)));
        $minutes = max(1, min(1440, (int) ($this->config['max_crawl_minutes'] ?? 60)));
        $config = ['crawl_config' => [
            'max_pages' => $maxPages,
            'concurrency_per_host' => $parallel,
            'max_crawl_minutes' => $minutes,
        ]];

        if ($renderJavascript !== null) {
            $config['crawl_config']['render_javascript'] = $renderJavascript;
        }

        $found = $this->ok($this->call('GET', "/orgs/$org/websites", null, [
            'q' => $bare,
            'include_archived' => 'true',
            'limit' => 50,
        ]));
        foreach ($found['items'] ?? [] as $w) {
            $domain = strtolower((string) $w['primary_domain']);
            if (in_array($domain, [strtolower($host), strtolower($bare), 'www.'.strtolower($bare)], true)) {
                // The engine replaces crawl_config as a whole, so start from
                // the stored one (schedule, kept query parameters, delays).
                $patch = ['crawl_config' => $config['crawl_config'] + (array) ($w['crawl_config'] ?? [])];
                if (! empty($w['archived_at'])) {
                    $patch['archived'] = false;
                }

                return $this->ok($this->call('PATCH', "/orgs/$org/websites/{$w['id']}", $patch));
            }
        }

        $website = $this->ok($this->call('POST', "/orgs/$org/websites", [
            'project_id' => $this->projectId(),
            'name' => $host,
            'primary_domain' => $host,
            'industry' => 'other',
        ] + $config));
        $this->ok($this->call('POST', "/orgs/$org/websites/{$website['id']}/environments", [
            'name' => 'Production',
            'kind' => 'production',
            'base_url' => $origin,
        ]));

        return $website;
    }

    /**
     * The website for this host and a crawl of it. When seo:prune deleted the
     * site's old data between the two calls, starts once more from scratch.
     *
     * @return array{0: array<string, mixed>, 1: array<string, mixed>}
     */
    public function startCheck(string $origin, string $host, int $maxPages, ?bool $renderJavascript = null): array
    {
        $website = $this->websiteFor($origin, $host, $maxPages, $renderJavascript);
        try {
            return [$website, $this->startCrawl((string) $website['id'])];
        } catch (EngineException $e) {
            if ($e->getCode() !== 404) {
                throw $e;
            }
        }
        $website = $this->websiteFor($origin, $host, $maxPages, $renderJavascript);

        return [$website, $this->startCrawl((string) $website['id'])];
    }

    /**
     * Starts a crawl, or returns the one already running for this website.
     *
     * @return array<string, mixed>
     */
    public function startCrawl(string $websiteId): array
    {
        $org = $this->orgId();
        $res = $this->call('POST', "/orgs/$org/websites/$websiteId/crawls");
        if ($res->status() === 409) {
            $crawls = $this->ok($this->call('GET', "/orgs/$org/websites/$websiteId/crawls", null, ['limit' => 200]));
            foreach (array_reverse($crawls['items'] ?? []) as $c) {
                if (in_array($c['status'], ['queued', 'running', 'paused'], true)) {
                    return $c;
                }
            }
        }

        return $this->ok($res);
    }

    /** @return array<string, mixed> */
    public function crawl(string $crawlId): array
    {
        return $this->ok($this->call('GET', '/orgs/'.$this->orgId()."/crawls/$crawlId"));
    }

    /** @return list<array<string, mixed>> */
    public function crawlPages(string $crawlId, string $state, int $limit = 20): array
    {
        $res = $this->ok($this->call('GET', '/orgs/'.$this->orgId()."/crawls/$crawlId/pages", null, [
            'state' => $state,
            'limit' => $limit,
        ]));

        return $res['items'] ?? [];
    }

    /**
     * Deletes the engine's website with everything stored for it: 'deleted',
     * 'gone' when it was already deleted, or 'busy' while a crawl of it is
     * still queued, running or being analysed.
     */
    public function deleteWebsite(string $websiteId): string
    {
        $res = $this->call('DELETE', '/orgs/'.$this->orgId()."/websites/$websiteId");
        if ($res->status() === 404) {
            return 'gone';
        }
        if ($res->status() === 409) {
            return 'busy';
        }
        $this->ok($res);

        return 'deleted';
    }

    public function cancelCrawl(string $crawlId): void
    {
        $this->ok($this->call('POST', '/orgs/'.$this->orgId()."/crawls/$crawlId/cancel"));
    }

    /** @return array<string, mixed> */
    public function report(string $websiteId): array
    {
        return $this->ok($this->call('GET', '/orgs/'.$this->orgId()."/websites/$websiteId/report/full"));
    }

    /**
     * The engine's own export (markdown, html or pdf) of the website report.
     * Times are printed in the configured report time zone; the PDF also
     * carries the configured brand. $detailsUrl, when given, is printed as
     * the link to the full findings online.
     */
    public function export(string $websiteId, string $format, ?string $detailsUrl = null): string
    {
        $report = $this->config['report'] ?? [];
        $query = ['format' => $format, 'tz' => self::utcOffset($report['timezone'] ?? 'UTC')];
        if ($detailsUrl !== null && preg_match('#^https?://#i', $detailsUrl)) {
            // Printed in the report as the link to every finding online.
            $query['details_url'] = $detailsUrl;
        }
        if ($format === 'pdf') {
            $query += array_filter([
                'brand_name' => $report['brand_name'] ?? null,
                'brand_url' => $report['brand_url'] ?? null,
                'brand_accent' => $report['brand_accent'] ?? null,
            ]);
        }
        $res = $this->call('GET', '/orgs/'.$this->orgId()."/websites/$websiteId/report/full", null, $query);
        if (! $res->successful()) {
            throw new EngineException('The SEO engine could not export the report ('.$res->status().').');
        }

        return $res->body();
    }

    /** The current UTC offset of a time zone, as "+03:00". Unknown zones fall back to UTC. */
    public static function utcOffset(string $zone): string
    {
        try {
            return (new \DateTimeImmutable('now', new \DateTimeZone($zone)))->format('P');
        } catch (\Throwable) {
            return '+00:00';
        }
    }
}
