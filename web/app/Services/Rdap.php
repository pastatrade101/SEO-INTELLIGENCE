<?php

namespace App\Services;

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Http;

/**
 * Domain registration dates over RDAP, the registries' JSON replacement for
 * WHOIS. IANA's bootstrap file says which server answers for each ending
 * (.com, .tours, ...). Country endings without RDAP, such as .tz, have no
 * server there: their dates are typed in by hand.
 */
class Rdap
{
    private const BOOTSTRAP = 'https://data.iana.org/rdap/dns.json';

    // Registry statuses that mean the domain is, or is about to be, offline.
    public const ALARMING = ['client hold', 'server hold', 'redemption period', 'pending delete', 'pending restore', 'inactive'];

    // Second-level endings sold like top-level ones (example.co.tz).
    private const SECOND_LEVEL = ['co', 'or', 'ac', 'go', 'ne', 'sc', 'me', 'com', 'net', 'org', 'gov', 'edu'];

    /** The registered domain of a host: www.shop.example.co.tz -> example.co.tz. */
    public static function registered(string $host): string
    {
        $labels = explode('.', strtolower(trim($host, '.')));
        $keep = count($labels) >= 3 && in_array($labels[count($labels) - 2], self::SECOND_LEVEL, true) && strlen(end($labels)) === 2 ? 3 : 2;

        return implode('.', array_slice($labels, -$keep));
    }

    /** The RDAP server for a domain's ending, or null when the registry has none. */
    public function server(string $domain): ?string
    {
        $tld = substr(strrchr('.'.$domain, '.'), 1);
        $map = Cache::remember('rdap-bootstrap', now()->addDays(7), function () {
            $res = Http::timeout(20)->connectTimeout(8)->acceptJson()->get(self::BOOTSTRAP);
            if (! $res->successful()) {
                throw new MonitorException('The list of domain registries (IANA) did not load.');
            }
            $map = [];
            foreach ($res->json('services') ?? [] as [$tlds, $urls]) {
                $https = collect($urls)->first(fn ($u) => str_starts_with($u, 'https://')) ?? $urls[0] ?? null;
                foreach ($tlds as $t) {
                    $map[strtolower($t)] = $https;
                }
            }

            return $map;
        });

        return $map[$tld] ?? null;
    }

    /**
     * The domain's expiry date, registrar and registry statuses.
     *
     * @return array{expires_on: ?string, registrar: ?string, statuses: list<string>}
     *
     * @throws MonitorException when the registry has no RDAP or does not answer
     */
    public function lookup(string $domain, string $timezone): array
    {
        $server = $this->server($domain);
        if (! $server) {
            $tld = substr(strrchr('.'.$domain, '.'), 1);
            throw new MonitorException(".$tld domains cannot be looked up automatically yet. Type the date from the registrar.");
        }
        try {
            $res = Http::timeout(20)->connectTimeout(8)->accept('application/rdap+json, application/json')
                ->get(rtrim($server, '/').'/domain/'.rawurlencode($domain));
        } catch (ConnectionException) {
            throw new MonitorException('The domain registry did not answer.');
        }
        if ($res->status() === 404) {
            throw new MonitorException('The registry does not know this domain.');
        }
        if (! $res->successful()) {
            throw new MonitorException("The domain registry answered {$res->status()}.");
        }

        $expires = null;
        foreach ($res->json('events') ?? [] as $e) {
            if (($e['eventAction'] ?? null) === 'expiration' && ! empty($e['eventDate'])) {
                $expires = Carbon::parse($e['eventDate'])->setTimezone($timezone)->toDateString();
            }
        }
        $registrar = null;
        foreach ($res->json('entities') ?? [] as $entity) {
            if (in_array('registrar', $entity['roles'] ?? [], true)) {
                foreach ($entity['vcardArray'][1] ?? [] as $field) {
                    if (($field[0] ?? null) === 'fn' && is_string($field[3] ?? null)) {
                        $registrar = $field[3];
                    }
                }
            }
        }

        return [
            'expires_on' => $expires,
            'registrar' => $registrar,
            'statuses' => array_values(array_map('strtolower', (array) ($res->json('status') ?? []))),
        ];
    }
}
