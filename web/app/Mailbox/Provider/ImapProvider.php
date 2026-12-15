<?php

namespace App\Mailbox\Provider;

use App\Mailbox\Hosts;
use App\Mailbox\MailError;
use Throwable;

/** Real IMAP servers, after Hosts has checked the name, port and addresses. */
final class ImapProvider implements MailProvider
{
    public function __construct(private readonly Hosts $hosts, private readonly int $timeout = 20) {}

    public function connect(array $server, string $password): MailSession
    {
        $host = strtolower(trim($server['host']));
        $port = (int) $server['port'];
        $security = $server['security'] === 'starttls' ? 'starttls' : 'ssl';
        $address = $this->hosts->check($host, $port, Hosts::IMAP_PORTS);

        $wire = ImapWire::make($host, $security, $this->timeout);
        try {
            $wire->connect($address, $port);
        } catch (Throwable $e) {
            throw self::connectError($e, $host, $port);
        }

        try {
            $wire->login($server['username'], $password);
        } catch (Throwable) {
            $wire->logout();
            throw new MailError('auth', 'The server refused the username or password.');
        }

        return new ImapSession($wire);
    }

    private static function connectError(Throwable $e, string $host, int $port): MailError
    {
        $text = strtolower($e->getMessage().' '.($e->getPrevious()?->getMessage() ?? ''));
        if (str_contains($text, 'certificate') || str_contains($text, 'ssl') || str_contains($text, 'tls') || str_contains($text, 'crypto')) {
            return new MailError('tls', "The secure connection to {$host} failed: its certificate could not be checked, or this encryption setting is wrong. Try SSL/TLS on port 993.");
        }
        if (str_contains($text, 'timed out')) {
            return new MailError('connect', "{$host} did not answer on port {$port} in time.");
        }

        return new MailError('connect', "Could not reach {$host} on port {$port}. Check the server name and port.");
    }
}
