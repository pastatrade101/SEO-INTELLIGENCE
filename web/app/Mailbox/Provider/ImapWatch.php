<?php

namespace App\Mailbox\Provider;

use App\Mailbox\MailError;
use Throwable;

/**
 * IMAP IDLE on one folder, opened read-only (EXAMINE), so watching never
 * changes anything on the server. Lines from the server become 'new',
 * 'changed' or 'closed'; keep-alives ("* OK Still here") are ignored.
 */
final class ImapWatch implements MailWatch
{
    private function __construct(private readonly ImapWire $wire) {}

    /** @throws MailError kind 'unsupported' when the server has no IDLE */
    public static function start(ImapWire $wire, string $folder): self
    {
        try {
            $caps = $wire->getCapabilities()->data();
        } catch (Throwable) {
            $caps = [];
        }
        $caps = array_map(fn ($c) => strtoupper((string) $c), is_array($caps) ? array_filter($caps, 'is_scalar') : []);
        if (! in_array('IDLE', $caps, true)) {
            throw new MailError('unsupported', 'This mail server cannot announce new mail (no IMAP IDLE); it is read every few minutes instead.');
        }
        try {
            $wire->examineFolder($folder)->validatedData();
            $wire->idleStart();
        } catch (Throwable) {
            throw new MailError('server', 'The mail server refused to watch the inbox.');
        }

        return new self($wire);
    }

    public function stream()
    {
        return $this->wire->socket();
    }

    public function changes(): array
    {
        try {
            return self::read($this->wire->available());
        } catch (Throwable) {
            return ['closed'];
        }
    }

    public function renew(): array
    {
        try {
            $lines = $this->wire->idleDone();
            $lines = [...$lines, ...$this->wire->idleStart()];

            return self::read($lines);
        } catch (Throwable) {
            return ['closed'];
        }
    }

    public function close(): void
    {
        try {
            $this->wire->idleDone();
        } catch (Throwable) {
        }
        try {
            $this->wire->logout();
        } catch (Throwable) {
        }
    }

    /**
     * @param  list<string>  $lines
     * @return list<string>
     */
    public static function read(array $lines): array
    {
        $out = [];
        foreach ($lines as $line) {
            $event = match (true) {
                (bool) preg_match('/^\* \d+ EXISTS\b/i', $line) => 'new',
                (bool) preg_match('/^\* \d+ (EXPUNGE|FETCH)\b/i', $line) => 'changed',
                (bool) preg_match('/^\* BYE\b/i', $line) => 'closed',
                (bool) preg_match('/^[A-Za-z0-9]+ (NO|BAD)\b/', $line) => 'closed',
                default => null,
            };
            if ($event !== null && ! in_array($event, $out, true)) {
                $out[] = $event;
            }
        }

        return $out;
    }
}
