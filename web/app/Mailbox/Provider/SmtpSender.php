<?php

namespace App\Mailbox\Provider;

use App\Mailbox\Hosts;
use App\Mailbox\MailError;
use App\Mailbox\SendError;
use Symfony\Component\Mailer\Envelope;
use Symfony\Component\Mailer\Exception\TransportExceptionInterface;
use Symfony\Component\Mime\Address;
use Symfony\Component\Mime\RawMessage;
use Throwable;

/**
 * Sends one message over SMTP to a checked public address, with the
 * certificate checked against the server's name and TLS 1.2 or 1.3 only:
 * port 465 (TLS from the start) or 587 (STARTTLS, required).
 */
final class SmtpSender
{
    public function __construct(private readonly Hosts $hosts, private readonly int $timeout = 30) {}

    /**
     * @param  array{host: string, port: int, security: string, username: string}  $server
     * @param  list<string>  $recipients
     * @return string the server's answer to the message ("250 OK …")
     *
     * @throws SendError|MailError
     */
    public function send(array $server, string $password, string $from, array $recipients, string $raw): string
    {
        $wire = $this->wire($server, $password);
        try {
            $sent = $wire->send(new RawMessage($raw), new Envelope(new Address($from), array_map(fn ($r) => new Address($r), $recipients)));

            return mb_substr(trim((string) ($sent?->getDebug() ? self::lastReply($sent->getDebug()) : '250 OK')), 0, 300);
        } catch (TransportExceptionInterface $e) {
            throw self::error($e, $wire->stage);
        } finally {
            try {
                $wire->stop();
            } catch (Throwable) {
            }
        }
    }

    /** Signs in and out without sending anything (Test connection). @throws SendError|MailError */
    public function check(array $server, string $password): void
    {
        $wire = $this->wire($server, $password);
        try {
            $wire->start();
        } catch (TransportExceptionInterface $e) {
            throw self::error($e, 'connect');
        } finally {
            try {
                $wire->stop();
            } catch (Throwable) {
            }
        }
    }

    private function wire(array $server, string $password): SmtpWire
    {
        $host = strtolower(trim($server['host']));
        $port = (int) $server['port'];
        $address = $this->hosts->check($host, $port, Hosts::SMTP_PORTS);
        $wire = new SmtpWire($address, $port, $port === 465);
        $wire->setRequireTls(true);
        $wire->setUsername($server['username']);
        $wire->setPassword($password);
        $wire->setLocalDomain((string) (parse_url((string) config('app.url'), PHP_URL_HOST) ?: 'localhost'));
        $stream = $wire->getStream();
        $stream->setTimeout($this->timeout);
        $stream->setStreamOptions(['ssl' => [
            'peer_name' => $host,
            'verify_peer' => true,
            'verify_peer_name' => true,
            'allow_self_signed' => false,
            'SNI_enabled' => true,
            'crypto_method' => STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT | STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT,
        ]]);

        return $wire;
    }

    private static function error(TransportExceptionInterface $e, string $stage): SendError
    {
        $text = $e->getMessage();
        $code = (int) $e->getCode();
        if (preg_match('/\b([245]\d\d)\b/', $text, $m) && $code < 200) {
            $code = (int) $m[1];
        }
        $lower = strtolower($text);
        $said = self::said($text);

        if ($stage === 'dot' && ($code < 400 || $code === 0)) {
            return new SendError('The connection broke after the message was handed to the mail server. It may or may not have been delivered: check the Sent folder or ask the recipient before sending it again.', maybeSent: true);
        }
        if ($code === 535 || $code === 534 || str_contains($lower, 'authenticat')) {
            return new SendError('The mail server refused the username or password for sending. Fix them in Mailboxes.');
        }
        if (str_contains($lower, 'certificate') || str_contains($lower, 'ssl') || str_contains($lower, 'tls') || str_contains($lower, 'crypto')) {
            return new SendError('The secure connection to the sending server failed. Check the outgoing server and port (465 or 587).');
        }
        if ($code >= 500) {
            return new SendError('The mail server refused this message'.($said !== '' ? ": {$said}" : '.'));
        }
        if ($code >= 400) {
            return new SendError('The mail server asked to try again later'.($said !== '' ? ": {$said}" : '.'), temporary: true);
        }

        return new SendError('Could not reach the sending server. It will be tried again.', temporary: true);
    }

    /** The server's own words, without codes, cut short. */
    private static function said(string $text): string
    {
        if (preg_match('/with message "(.+?)"\.?$/s', $text, $m)) {
            $text = $m[1];
        }
        $text = trim((string) preg_replace('/^\d{3}[ -](\d\.\d\.\d+ )?/m', '', $text));

        return mb_substr((string) preg_replace('/\s+/', ' ', $text), 0, 200);
    }

    private static function lastReply(string $debug): string
    {
        $lines = array_values(array_filter(preg_split('/\R/', $debug) ?: [], fn ($l) => str_starts_with($l, '< 250')));

        return $lines !== [] ? substr((string) end($lines), 2) : '250 OK';
    }
}
