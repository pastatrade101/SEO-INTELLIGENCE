<?php

namespace App\Mailbox\Provider;

use App\Mailbox\MailError;
use DateTimeInterface;
use Throwable;

/** A signed-in IMAP connection. Reads use EXAMINE and BODY.PEEK, so reading never marks mail read. */
final class ImapSession implements MailSession
{
    private const CHUNK = 20;

    private ?array $capabilities = null;

    private ?string $open = null;

    public function __construct(private readonly ImapWire $wire) {}

    public function folders(): array
    {
        $list = $this->call(fn () => $this->wire->folders('', '*')->validatedData(), 'list the folders');
        $out = [];
        foreach ((array) $list as $path => $info) {
            $path = (string) $path;
            $flags = array_map(fn ($f) => strtolower((string) $f), (array) ($info['flags'] ?? []));
            $delimiter = isset($info['delimiter']) && is_string($info['delimiter']) && $info['delimiter'] !== 'NIL' ? $info['delimiter'] : null;
            $out[] = [
                'path' => $path,
                'name' => self::displayName($path, $delimiter),
                'delimiter' => $delimiter,
                'special_use' => self::specialUse($path, $delimiter, $flags),
                'selectable' => ! in_array('\\noselect', $flags, true) && ! in_array('\\nonexistent', $flags, true),
            ];
        }

        return $out;
    }

    public function open(string $path, bool $write = false): array
    {
        $r = $this->call(fn () => ($write ? $this->wire->selectFolder($path) : $this->wire->examineFolder($path))->validatedData(), 'open a folder');
        $this->open = $path;

        return [
            'uidvalidity' => (int) ($r['uidvalidity'] ?? 0),
            'uidnext' => (int) ($r['uidnext'] ?? 0),
            'exists' => (int) ($r['exists'] ?? 0),
        ];
    }

    public function search(?DateTimeInterface $since): array
    {
        $criteria = $since === null ? 'ALL' : 'SINCE '.$since->format('j-M-Y');
        $ids = $this->call(fn () => $this->wire->search([$criteria])->data(), 'search a folder');
        $uids = [];
        foreach ((array) $ids as $id) {
            if (is_scalar($id) && ctype_digit((string) $id)) {
                $uids[] = (int) $id;
            }
        }
        sort($uids);

        return array_values(array_unique($uids));
    }

    public function fetch(array $uids): array
    {
        $out = [];
        foreach (array_chunk(array_values($uids), self::CHUNK) as $chunk) {
            $rows = $this->call(fn () => $this->wire->fetch(['BODY.PEEK[]', 'FLAGS'], $chunk)->data(), 'read messages');
            foreach ((array) $rows as $uid => $row) {
                if (! is_array($row)) {
                    continue;
                }
                $raw = null;
                foreach ($row as $key => $value) {
                    if (is_string($key) && str_starts_with(strtoupper($key), 'BODY[') && is_string($value)) {
                        $raw = $value;
                    }
                }
                if ($raw !== null) {
                    $out[(int) $uid] = ['raw' => $raw, 'flags' => self::flagList($row['FLAGS'] ?? [])];
                }
            }
        }

        return $out;
    }

    public function flags(array $uids = []): array
    {
        $out = [];
        $sets = $uids === [] ? [null] : array_chunk(array_values($uids), 500);
        foreach ($sets as $chunk) {
            $rows = $this->call(fn () => $chunk === null
                ? $this->wire->fetch(['FLAGS'], 1, INF)->data()
                : $this->wire->fetch(['FLAGS'], $chunk)->data(), 'read flags');
            foreach ((array) $rows as $uid => $flags) {
                $out[(int) $uid] = self::flagList($flags);
            }
        }

        return $out;
    }

    public function store(array $uids, array $flags, bool $add): void
    {
        if ($uids === []) {
            return;
        }
        $this->call(fn () => $this->wire->uidCommand('STORE', [self::set($uids), ($add ? '+' : '-').'FLAGS.SILENT', '('.implode(' ', $flags).')']), 'change flags');
    }

    public function move(array $uids, string $targetPath): void
    {
        if ($uids === []) {
            return;
        }
        $target = $this->wire->escapeString($targetPath);
        if ($this->can('MOVE')) {
            $this->call(fn () => $this->wire->uidCommand('MOVE', [self::set($uids), $target]), 'move messages');

            return;
        }
        $this->call(fn () => $this->wire->uidCommand('COPY', [self::set($uids), $target]), 'copy messages');
        $this->expunge($uids);
    }

    public function expunge(array $uids): void
    {
        if ($uids === []) {
            return;
        }
        $this->store($uids, ['\\Deleted'], true);
        if ($this->can('UIDPLUS')) {
            $this->call(fn () => $this->wire->uidCommand('EXPUNGE', [self::set($uids)]), 'delete messages');
        } else {
            $this->call(fn () => $this->wire->expunge(), 'delete messages');
        }
    }

    public function append(string $path, string $raw, array $flags): void
    {
        $this->call(fn () => $this->wire->appendMessage($path, $raw, $flags), 'save a copy of the message');
    }

    public function findMessageId(string $messageId): array
    {
        // Only the characters a Message-ID may have, so nothing else reaches the command line.
        if ($messageId === '' || preg_match('/^[A-Za-z0-9.!#$%&\'*+\/=?^_`{|}~@-]{1,250}$/', $messageId) !== 1) {
            return [];
        }
        $ids = $this->call(fn () => $this->wire->search(['HEADER', 'Message-ID', '"<'.$messageId.'>"'])->data(), 'search a folder');
        $uids = [];
        foreach ((array) $ids as $id) {
            if (is_scalar($id) && ctype_digit((string) $id)) {
                $uids[] = (int) $id;
            }
        }

        return array_values(array_unique($uids));
    }

    public function close(): void
    {
        try {
            $this->wire->logout();
        } catch (Throwable) {
            // Already gone.
        }
    }

    private function can(string $capability): bool
    {
        if ($this->capabilities === null) {
            try {
                $caps = $this->wire->getCapabilities()->data();
                $this->capabilities = array_map(fn ($c) => strtoupper((string) $c), is_array($caps) ? array_filter($caps, 'is_scalar') : []);
            } catch (Throwable) {
                $this->capabilities = [];
            }
        }

        return in_array(strtoupper($capability), $this->capabilities, true);
    }

    /** @return list<string> */
    private static function flagList(mixed $flags): array
    {
        return array_values(array_filter(array_map(fn ($f) => is_scalar($f) ? (string) $f : '', (array) $flags), fn ($f) => $f !== ''));
    }

    private static function set(array $uids): string
    {
        return implode(',', array_map('intval', $uids));
    }

    private static function displayName(string $path, ?string $delimiter): string
    {
        $name = $delimiter !== null && $delimiter !== '' ? (string) last(explode($delimiter, $path)) : $path;
        if (strtoupper($path) === 'INBOX') {
            return 'Inbox';
        }
        $decoded = @mb_convert_encoding($name, 'UTF-8', 'UTF7-IMAP');

        return is_string($decoded) && $decoded !== '' ? $decoded : $name;
    }

    private static function specialUse(string $path, ?string $delimiter, array $flags): ?string
    {
        if (strtoupper($path) === 'INBOX') {
            return 'inbox';
        }
        foreach (['\\sent' => 'sent', '\\drafts' => 'drafts', '\\trash' => 'trash', '\\junk' => 'junk', '\\archive' => 'archive'] as $flag => $use) {
            if (in_array($flag, $flags, true)) {
                return $use;
            }
        }
        if (in_array('\\all', $flags, true) || in_array('\\flagged', $flags, true)) {
            return null;
        }
        $leaf = strtolower($delimiter ? (string) last(explode($delimiter, $path)) : $path);

        return match ($leaf) {
            'sent', 'sent items', 'sent messages', 'sent mail' => 'sent',
            'drafts', 'draft' => 'drafts',
            'trash', 'deleted items', 'deleted messages', 'bin' => 'trash',
            'junk', 'spam', 'junk e-mail', 'junk email' => 'junk',
            'archive', 'archives' => 'archive',
            default => null,
        };
    }

    private function call(callable $fn, string $what): mixed
    {
        try {
            return $fn();
        } catch (MailError $e) {
            throw $e;
        } catch (Throwable $e) {
            $reason = trim(preg_replace('/\s+/', ' ', $e->getMessage()));
            $short = mb_substr(preg_replace('/^(TAG\d+\s+)?(NO|BAD)\s*/i', '', $reason), 0, 160);

            throw new MailError('server', "The mail server would not {$what}".($short !== '' ? ": {$short}" : '.'));
        }
    }
}
