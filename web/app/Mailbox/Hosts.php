<?php

namespace App\Mailbox;

use Closure;

/**
 * Checks a mail server's name before anything connects to it: a public DNS
 * name (no IP addresses, no internal names), an allowed port, and every
 * address it resolves to public. Returns the address to connect to, so what
 * was checked is what is used; the certificate is still checked against the
 * name.
 */
final class Hosts
{
    public const IMAP_PORTS = [993, 143];

    public const SMTP_PORTS = [465, 587];

    private const INTERNAL_SUFFIXES = ['.local', '.localhost', '.internal', '.lan', '.home', '.corp', '.intranet', '.private', '.test', '.example', '.invalid', '.onion'];

    /** @param  (Closure(string): list<string>)|null  $resolve  name => addresses (tests pass their own) */
    public function __construct(private readonly ?Closure $resolve = null) {}

    /** True for the in-memory dev mailbox's names (local development only). */
    public static function isFake(string $host): bool
    {
        return (bool) config('mailbox.dev_fake') && app()->environment('local', 'testing')
            && str_ends_with(strtolower($host), '.fake-mail.test');
    }

    /** Plain-words problem with a name and port, or null when it is allowed (no DNS lookup). */
    public static function problem(string $host, int $port, array $ports): ?string
    {
        $host = strtolower(trim($host));
        if ($host === '' || strlen($host) > 253) {
            return 'Enter the server name, e.g. imap.hostinger.com.';
        }
        if (filter_var(trim($host, '[]'), FILTER_VALIDATE_IP) !== false) {
            return 'Use the server\'s name, not an IP address.';
        }
        if (! preg_match('/^(?=.{1,253}$)([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/', $host)) {
            return 'That is not a server name. It looks like imap.example.com.';
        }
        if (self::isFake($host)) {
            return null;
        }
        foreach (self::INTERNAL_SUFFIXES as $suffix) {
            if (str_ends_with($host, $suffix)) {
                return 'Only public server names are allowed.';
            }
        }
        if (! in_array($port, $ports, true)) {
            return 'Use port '.implode(' or ', $ports).'.';
        }

        return null;
    }

    /** The checked address to connect to; throws MailError(host) when the server is not allowed. */
    public function check(string $host, int $port, array $ports): string
    {
        if (($p = self::problem($host, $port, $ports)) !== null) {
            throw new MailError('host', $p);
        }
        $host = strtolower(trim($host));
        if (self::isFake($host)) {
            return $host;
        }
        $addresses = $this->resolve($host);
        if ($addresses === []) {
            throw new MailError('host', "The name {$host} was not found. Check the spelling.");
        }
        foreach ($addresses as $ip) {
            if (! self::isPublic($ip)) {
                throw new MailError('host', 'Only public server names are allowed.');
            }
        }
        $v4 = array_values(array_filter($addresses, fn ($ip) => str_contains($ip, '.')));

        return $v4[0] ?? $addresses[0];
    }

    public static function isPublic(string $ip): bool
    {
        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE) === false) {
            return false;
        }
        // Carrier-grade NAT, benchmarking and IPv6 unique-local/link-local ranges PHP does not refuse itself.
        foreach (['100.64.0.0/10', '198.18.0.0/15'] as $cidr) {
            if (self::inV4($ip, $cidr)) {
                return false;
            }
        }

        return ! (str_contains($ip, ':') && preg_match('/^(fc|fd|fe8|fe9|fea|feb)/i', $ip));
    }

    /** @return list<string> */
    private function resolve(string $host): array
    {
        if ($this->resolve !== null) {
            return ($this->resolve)($host);
        }
        $out = [];
        foreach ([DNS_A, DNS_AAAA] as $type) {
            $records = @dns_get_record($host, $type);
            foreach ($records ?: [] as $r) {
                $out[] = $r['ip'] ?? $r['ipv6'] ?? null;
            }
        }

        if ($out === []) {
            $out = @gethostbynamel($host) ?: [];
        }

        return array_values(array_unique(array_filter($out)));
    }

    private static function inV4(string $ip, string $cidr): bool
    {
        if (! str_contains($ip, '.')) {
            return false;
        }
        [$net, $bits] = explode('/', $cidr);
        $mask = -1 << (32 - (int) $bits);

        return (ip2long($ip) & $mask) === (ip2long($net) & $mask);
    }
}
