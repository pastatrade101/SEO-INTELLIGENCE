<?php

namespace App\Mailbox\Provider;

use App\Mailbox\MailError;
use App\Mailbox\SendError;
use DateTimeInterface;

/**
 * An in-memory mail server with IMAP's rules (folders, UIDs, UIDVALIDITY,
 * flags, MOVE, EXPUNGE). Tests use it directly; in local development
 * (MAILBOX_DEV_FAKE=true) mailboxes on *.fake-mail.test use it, saved in
 * storage so the web app and mail:sync see the same mailbox. It never opens
 * a socket. The password "wrong" is refused, any other is accepted.
 */
final class FakeProvider implements MailProvider
{
    /** @var array<string, array> mailbox key => state (tests) */
    private static array $memory = [];

    public int $connects = 0;

    public function __construct(private readonly ?string $directory = null) {}

    public function connect(array $server, string $password): MailSession
    {
        $this->connects++;
        self::refuse($server, $password);

        return new FakeSession($this, self::key($server));
    }

    /**
     * The pretend outgoing server. Recipients at refuse.example.test are refused,
     * at later.example.test asked to try later, at cut.example.test cut off after
     * the hand-over (may or may not have gone). Mail to the mailbox itself lands in
     * its inbox (smtp.<host> sends for imap.<host>), so a demo can write to itself.
     */
    public function send(array $server, string $password, string $from, array $recipients, string $raw): string
    {
        $this->checkSending($server, $password);
        $domains = array_map(fn ($r) => strtolower((string) substr(strrchr($r, '@') ?: '', 1)), $recipients);
        if (in_array('refuse.example.test', $domains, true)) {
            throw new SendError('The mail server refused this message: 550 mailbox unavailable');
        }
        if (in_array('later.example.test', $domains, true)) {
            throw new SendError('The mail server asked to try again later: 451 greylisted', temporary: true);
        }
        $key = self::key($server);
        $state = $this->load($key);
        $state['sent'][] = ['from' => $from, 'to' => array_values($recipients), 'raw' => $raw, 'at' => time()];
        $this->save($key, $state);
        // Mail to the mailbox itself lands in its inbox (the incoming server: smtp.… → imap.…).
        if (in_array(strtolower($server['username']), array_map('strtolower', $recipients), true)) {
            $inbox = self::key(['host' => (string) preg_replace('/^smtp\./i', 'imap.', $server['host']), 'username' => $server['username']]);
            $mine = $this->load($inbox);
            self::append($mine, 'INBOX', $raw, [], time());
            $this->save($inbox, $mine);
        }
        if (in_array('cut.example.test', $domains, true)) {
            throw new SendError('The connection broke after the message was handed to the mail server. It may or may not have been delivered: check the Sent folder or ask the recipient before sending it again.', maybeSent: true);
        }

        return '250 OK queued as fake';
    }

    public function checkSending(array $server, string $password): void
    {
        if ($password === 'wrong') {
            throw new SendError('The mail server refused the username or password for sending. Fix them in Mailboxes.');
        }
        if (str_starts_with(strtolower($server['host']), 'down.')) {
            throw new SendError('Could not reach the sending server. It will be tried again.', temporary: true);
        }
    }

    /** @return list<array{from: string, to: list<string>, raw: string, at: int}> what the pretend server sent (tests) */
    public function sent(array $server): array
    {
        return $this->load(self::key($server))['sent'] ?? [];
    }

    /** IDLE on the dev mailbox; a host starting with "noidle." has none, like some servers. */
    public function watch(array $server, string $password, string $folder): MailWatch
    {
        self::refuse($server, $password);
        if (str_starts_with(strtolower($server['host']), 'noidle.')) {
            throw new MailError('unsupported', 'This mail server cannot announce new mail (no IMAP IDLE); it is read every few minutes instead.');
        }

        return new FakeWatch($this, self::key($server), $folder);
    }

    private static function refuse(array $server, string $password): void
    {
        if ($password === 'wrong') {
            throw new MailError('auth', 'The server refused the username or password.');
        }
        if (str_starts_with(strtolower($server['host']), 'down.')) {
            throw new MailError('connect', "Could not reach {$server['host']} on port {$server['port']}. Check the server name and port.");
        }
    }

    public static function key(array $server): string
    {
        return strtolower($server['host'].'|'.$server['username']);
    }

    public static function reset(): void
    {
        self::$memory = [];
    }

    /** Puts a message in a folder as if it had just arrived; returns its UID. */
    public function deliver(array $server, string $raw, string $folder = 'INBOX', array $flags = [], ?DateTimeInterface $date = null): int
    {
        $key = self::key($server);
        $state = $this->load($key);
        $uid = self::append($state, $folder, $raw, $flags, $date?->getTimestamp() ?? time());
        $this->save($key, $state);

        return $uid;
    }

    /** Changes a folder's UIDVALIDITY and renumbers its messages, as some servers do after a rebuild. */
    public function renumber(array $server, string $folder): void
    {
        $key = self::key($server);
        $state = $this->load($key);
        $old = $state['folders'][$folder]['messages'];
        $state['folders'][$folder]['uidvalidity']++;
        $state['folders'][$folder]['messages'] = [];
        $state['folders'][$folder]['uidnext'] = 1;
        foreach ($old as $m) {
            self::append($state, $folder, $m['raw'], $m['flags'], $m['date']);
        }
        $this->save($key, $state);
    }

    /** @return array<int, array{raw: string, flags: list<string>, date: int}> a folder's messages by UID (tests) */
    public function messages(array $server, string $folder): array
    {
        return $this->load(self::key($server))['folders'][$folder]['messages'] ?? [];
    }

    public function load(string $key): array
    {
        if ($this->directory === null) {
            return self::$memory[$key] ??= self::empty();
        }
        $file = $this->file($key);
        if (! is_file($file)) {
            $state = self::empty();
            DevMailbox::seed($state);
            $this->save($key, $state);

            return $state;
        }

        return json_decode((string) file_get_contents($file), true) ?: self::empty();
    }

    public function save(string $key, array $state): void
    {
        if ($this->directory === null) {
            self::$memory[$key] = $state;

            return;
        }
        if (! is_dir($this->directory)) {
            mkdir($this->directory, 0700, true);
        }
        file_put_contents($this->file($key), json_encode($state), LOCK_EX);
    }

    public static function append(array &$state, string $folder, string $raw, array $flags, int $date): int
    {
        $f = &$state['folders'][$folder];
        $uid = $f['uidnext']++;
        $f['messages'][$uid] = ['raw' => $raw, 'flags' => array_values($flags), 'date' => $date];

        return $uid;
    }

    private static function empty(): array
    {
        $folder = fn (?string $use) => ['special_use' => $use, 'uidvalidity' => 1000 + random_int(1, 999), 'uidnext' => 1, 'messages' => []];

        return ['folders' => [
            'INBOX' => $folder('inbox'),
            'INBOX.Sent' => $folder('sent'),
            'INBOX.Drafts' => $folder('drafts'),
            'INBOX.Archive' => $folder('archive'),
            'INBOX.Junk' => $folder('junk'),
            'INBOX.Trash' => $folder('trash'),
        ]];
    }

    private function file(string $key): string
    {
        return $this->directory.'/'.sha1($key).'.json';
    }
}

final class FakeSession implements MailSession
{
    private ?string $open = null;

    private bool $write = false;

    public function __construct(private readonly FakeProvider $provider, private readonly string $key) {}

    public function folders(): array
    {
        $out = [];
        foreach ($this->state()['folders'] as $path => $f) {
            $out[] = ['path' => $path, 'name' => $path === 'INBOX' ? 'Inbox' : substr($path, 6), 'delimiter' => '.', 'special_use' => $f['special_use'], 'selectable' => true];
        }

        return $out;
    }

    public function open(string $path, bool $write = false): array
    {
        $f = $this->state()['folders'][$path] ?? throw new MailError('server', 'The mail server would not open a folder: no such folder.');
        $this->open = $path;
        $this->write = $write;

        return ['uidvalidity' => $f['uidvalidity'], 'uidnext' => $f['uidnext'], 'exists' => count($f['messages'])];
    }

    public function search(?DateTimeInterface $since): array
    {
        $uids = [];
        foreach ($this->folder()['messages'] as $uid => $m) {
            if ($since === null || $m['date'] >= strtotime($since->format('Y-m-d'))) {
                $uids[] = (int) $uid;
            }
        }
        sort($uids);

        return $uids;
    }

    public function fetch(array $uids): array
    {
        $out = [];
        foreach ($uids as $uid) {
            if ($m = $this->folder()['messages'][$uid] ?? null) {
                $out[$uid] = ['raw' => $m['raw'], 'flags' => $m['flags']];
            }
        }

        return $out;
    }

    public function flags(array $uids = []): array
    {
        $out = [];
        foreach ($this->folder()['messages'] as $uid => $m) {
            if ($uids === [] || in_array((int) $uid, $uids, true)) {
                $out[(int) $uid] = $m['flags'];
            }
        }

        return $out;
    }

    public function store(array $uids, array $flags, bool $add): void
    {
        $this->mustWrite();
        $this->change(function (array &$folder) use ($uids, $flags, $add) {
            foreach ($uids as $uid) {
                if (isset($folder['messages'][$uid])) {
                    $now = $folder['messages'][$uid]['flags'];
                    $folder['messages'][$uid]['flags'] = array_values($add ? array_unique(array_merge($now, $flags)) : array_diff($now, $flags));
                }
            }
        });
    }

    public function move(array $uids, string $targetPath): void
    {
        $this->mustWrite();
        $state = $this->state();
        if (! isset($state['folders'][$targetPath])) {
            throw new MailError('server', 'The mail server would not move messages: no such folder.');
        }
        foreach ($uids as $uid) {
            if ($m = $state['folders'][$this->open]['messages'][$uid] ?? null) {
                unset($state['folders'][$this->open]['messages'][$uid]);
                FakeProvider::append($state, $targetPath, $m['raw'], $m['flags'], $m['date']);
            }
        }
        $this->provider->save($this->key, $state);
    }

    public function expunge(array $uids): void
    {
        $this->mustWrite();
        $this->change(function (array &$folder) use ($uids) {
            foreach ($uids as $uid) {
                unset($folder['messages'][$uid]);
            }
        });
    }

    public function append(string $path, string $raw, array $flags): void
    {
        $state = $this->state();
        if (! isset($state['folders'][$path])) {
            throw new MailError('server', 'The mail server refused to save a copy of the message.');
        }
        FakeProvider::append($state, $path, $raw, $flags, time());
        $this->provider->save($this->key, $state);
    }

    public function findMessageId(string $messageId): array
    {
        $out = [];
        foreach ($this->folder()['messages'] as $uid => $m) {
            if (preg_match('/^Message-ID:\s*<([^>]+)>/mi', (string) strstr($m['raw'], "\r\n\r\n", true) ?: $m['raw'], $x) && $x[1] === $messageId) {
                $out[] = (int) $uid;
            }
        }

        return $out;
    }

    public function close(): void {}

    private function state(): array
    {
        return $this->provider->load($this->key);
    }

    private function folder(): array
    {
        return $this->state()['folders'][$this->open] ?? ['messages' => []];
    }

    private function change(callable $fn): void
    {
        $state = $this->state();
        $fn($state['folders'][$this->open]);
        $this->provider->save($this->key, $state);
    }

    private function mustWrite(): void
    {
        if (! $this->write) {
            throw new MailError('server', 'The mail server would not change a folder opened read-only.');
        }
    }
}
