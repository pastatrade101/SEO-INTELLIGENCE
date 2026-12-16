<?php

namespace App\Support;

use InvalidArgumentException;

/**
 * A website address someone typed, as the origin and host a check runs on.
 * Only public sites: no other schemes or ports, no user names, and nothing
 * that points into a private network (the engine must never be aimed inside).
 * Used by the check form and the WhatsApp assistant.
 */
class SiteAddress
{
    /**
     * @return array{0: string, 1: string} origin (scheme://host) and host
     *
     * @throws InvalidArgumentException with a message for the person who typed it
     */
    public function resolve(string $input): array
    {
        $input = trim($input);
        if (! preg_match('#^[a-z][a-z0-9+.-]*://#i', $input)) {
            $input = 'https://'.$input;
        }
        $parts = parse_url($input);
        $scheme = strtolower($parts['scheme'] ?? '');
        $host = strtolower($parts['host'] ?? '');

        if (! in_array($scheme, ['http', 'https'], true) || $host === '' || ! str_contains($host, '.') || isset($parts['user']) || isset($parts['pass']) || (isset($parts['port']) && ! in_array($parts['port'], [80, 443], true))) {
            throw new InvalidArgumentException('Enter a website address, for example example.com.');
        }
        $ip = $this->lookup($host);
        if ($ip === $host && ! filter_var($host, FILTER_VALIDATE_IP)) {
            throw new InvalidArgumentException("Couldn't find $host. Check the spelling.");
        }
        if (! filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE)) {
            throw new InvalidArgumentException('That address points to a private network. Only public websites can be checked.');
        }

        return ["$scheme://$host", $host];
    }

    /** The host's IPv4 address, or the host itself when it has none. */
    protected function lookup(string $host): string
    {
        return gethostbyname($host);
    }
}
