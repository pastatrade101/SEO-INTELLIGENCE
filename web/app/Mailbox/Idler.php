<?php

namespace App\Mailbox;

use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Provider\MailWatch;
use App\Models\MailAccount;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * Instant mail: keeps one IMAP IDLE line open to each connected mailbox's
 * inbox and reads the mailbox the moment the server says something arrived,
 * so the "New email" alert reaches the phone within seconds instead of on the
 * next scheduled read (every MAILBOX_SYNC_MINUTES). The scheduled read stays
 * as the safety net.
 *
 * One process (`php artisan mail:idle`, kept running by the web container)
 * waits on every line at once with stream_select. Reads go through
 * Syncer::sync, whose lease keeps them from overlapping the one-minute loop.
 * A dropped line is opened again (5 s, then longer); a refused password waits
 * for new settings; a server without IDLE is asked again after 6 hours.
 */
final class Idler
{
    public const CACHE_KEY = 'mail.idle';

    /** Seconds between re-reading which mailboxes to watch. */
    private const RELOAD = 30;

    /** Seconds to wait before opening a line again, by failures in a row. */
    private const BACKOFF = [5, 15, 60, 300, 900];

    /**
     * @var array<int, array{fp: string, watch: ?MailWatch, state: string, note: ?string, retry_at: float,
     *     failures: int, dirty_at: ?float, renew_at: float, synced_at: float}>
     */
    private array $lines = [];

    private float $reloadAt = 0.0;

    /**
     * @param  float  $settle  seconds to wait after a change, for the rest of a burst
     * @param  float  $gap  least seconds between two reads of one mailbox
     * @param  int  $renewEvery  seconds between DONE and a new IDLE (servers drop an IDLE after ~30 minutes)
     */
    public function __construct(
        private readonly MailProvider $provider,
        private readonly Sealer $sealer,
        private readonly Syncer $syncer,
        private readonly float $settle = 1.5,
        private readonly float $gap = 3.0,
        private readonly int $renewEvery = 600,
    ) {}

    /** Watches until $seconds have passed or $stop says so; then closes every line. */
    /** @param  callable|null  $between  other work, run every round (sending: about every two seconds) */
    public function run(float $seconds, ?callable $stop = null, ?callable $between = null): void
    {
        $end = microtime(true) + $seconds;
        try {
            while (microtime(true) < $end && ! ($stop !== null && $stop())) {
                if (microtime(true) >= $this->reloadAt) {
                    $this->reload();
                }
                $this->tick(min($between !== null ? 2.0 : 5.0, max(0.0, $end - microtime(true))));
                if ($between !== null) {
                    $between();
                }
            }
        } finally {
            $this->closeAll();
        }
    }

    /** Which mailboxes to watch: connected, with a password, read once already, not paused. */
    public function reload(): void
    {
        $this->reloadAt = microtime(true) + self::RELOAD;
        $accounts = MailAccount::with('folders')->where('status', 'connected')->whereNotNull('secret')->whereNotNull('last_synced_at')->get()->keyBy('id');

        foreach ($this->lines as $id => $line) {
            $account = $accounts->get($id);
            if ($account === null || self::fingerprint($account) !== $line['fp']) {
                $line['watch']?->close();
                unset($this->lines[$id]);
            }
        }
        foreach ($accounts as $id => $account) {
            $this->lines[$id] ??= [
                'fp' => self::fingerprint($account), 'watch' => null, 'state' => 'starting', 'note' => null,
                'retry_at' => 0.0, 'failures' => 0, 'dirty_at' => null, 'renew_at' => 0.0, 'synced_at' => 0.0,
            ];
        }
        $this->report();
    }

    /** One round: open lines that are due, wait up to $wait seconds for news, renew, read what changed. */
    public function tick(float $wait = 5.0): void
    {
        $now = microtime(true);
        foreach (array_keys($this->lines) as $id) {
            if ($this->lines[$id]['watch'] === null && $now >= $this->lines[$id]['retry_at']) {
                $this->open($id);
            }
        }

        $this->wait($wait);

        $now = microtime(true);
        foreach (array_keys($this->lines) as $id) {
            $line = &$this->lines[$id];
            if ($line['watch'] !== null && $now >= $line['renew_at']) {
                $this->note($id, $line['watch']->renew());
                $line['renew_at'] = $now + $this->renewEvery;
            }
            if ($line['dirty_at'] !== null && $now >= $line['dirty_at'] + $this->settle && $now >= $line['synced_at'] + $this->gap) {
                $this->read($id);
            }
            unset($line);
        }
    }

    /** @return array<int, array{state: string, note: ?string}> for tests and the status board */
    public function states(): array
    {
        return array_map(fn ($l) => ['state' => $l['state'], 'note' => $l['note']], $this->lines);
    }

    /** What the admin page shows: which mailboxes have a live line (fresh for 3 minutes). */
    public static function status(): array
    {
        $s = Cache::get(self::CACHE_KEY);

        return is_array($s) && isset($s['accounts']) ? $s['accounts'] : [];
    }

    private function open(int $id): void
    {
        $line = &$this->lines[$id];
        $account = MailAccount::with('folders')->find($id);
        if ($account === null) {
            unset($this->lines[$id]);

            return;
        }
        try {
            $password = $this->sealer->open((string) $account->secret, $account->id);
            $inbox = $account->folder('inbox')?->path ?? 'INBOX';
            $line['watch'] = $this->provider->watch($account->imapServer(), $password, $inbox);
            $line['state'] = 'watching';
            $line['note'] = null;
            $line['failures'] = 0;
            $line['renew_at'] = microtime(true) + $this->renewEvery;
            // Mail may have landed between the last read and this line opening.
            $line['dirty_at'] ??= microtime(true);
        } catch (MailError|SealException $e) {
            $kind = $e instanceof MailError ? $e->kind : 'seal';
            $line['watch'] = null;
            $line['note'] = $e->getMessage();
            if ($kind === 'unsupported') {
                $line['state'] = 'unsupported';
                $line['retry_at'] = microtime(true) + 6 * 3600;
            } elseif (in_array($kind, ['auth', 'host', 'seal'], true)) {
                // The scheduled read reports it on the mailbox; new settings change the fingerprint and start over.
                $line['state'] = 'waiting';
                $line['retry_at'] = microtime(true) + 3600;
            } else {
                $this->failed($id);
            }
        } catch (Throwable $e) {
            Log::warning('mail: could not watch an inbox', ['account' => $id, 'error' => $e::class]);
            $line['note'] = 'Could not open the instant line; trying again.';
            $this->failed($id);
        }
        unset($line);
        $this->report();
    }

    private function wait(float $wait): void
    {
        $streams = [];
        $polled = [];
        foreach ($this->lines as $id => $line) {
            if ($line['watch'] === null) {
                continue;
            }
            $stream = $line['watch']->stream();
            if (is_resource($stream)) {
                $streams[$id] = $stream;
            } else {
                $polled[] = $id;
            }
        }
        // Wake up in time for a pending read or a line due to open.
        $now = microtime(true);
        foreach ($this->lines as $line) {
            if ($line['dirty_at'] !== null) {
                $wait = min($wait, max(0.0, max($line['dirty_at'] + $this->settle, $line['synced_at'] + $this->gap) - $now));
            }
            if ($line['watch'] === null) {
                $wait = min($wait, max(0.0, $line['retry_at'] - $now));
            }
        }
        if ($polled !== []) {
            $wait = min($wait, 1.0);
        }

        $ready = [];
        if ($streams !== []) {
            $read = array_values($streams);
            $write = $except = null;
            $n = @stream_select($read, $write, $except, (int) floor($wait), (int) (($wait - floor($wait)) * 1_000_000));
            if ($n !== false && $n > 0) {
                foreach ($streams as $id => $stream) {
                    if (in_array($stream, $read, true)) {
                        $ready[] = $id;
                    }
                }
            }
        } elseif ($wait > 0) {
            usleep((int) ($wait * 1_000_000));
        }

        foreach ([...$ready, ...$polled] as $id) {
            if (isset($this->lines[$id]['watch'])) {
                $this->note($id, $this->lines[$id]['watch']->changes());
            }
        }
    }

    /** @param  list<string>  $events */
    private function note(int $id, array $events): void
    {
        $line = &$this->lines[$id];
        if (in_array('new', $events, true) || in_array('changed', $events, true)) {
            $line['dirty_at'] ??= microtime(true);
        }
        if (in_array('closed', $events, true)) {
            $line['watch']?->close();
            $line['watch'] = null;
            // Something may have arrived while the line was down.
            $line['dirty_at'] ??= microtime(true);
            $this->failed($id);
        }
        unset($line);
    }

    private function read(int $id): void
    {
        $account = MailAccount::find($id);
        if ($account === null || $account->status === 'paused' || $account->secret === null) {
            $this->lines[$id]['dirty_at'] = null;

            return;
        }
        $r = $this->syncer->sync($account);
        $this->lines[$id]['synced_at'] = microtime(true);
        // Busy: the one-minute loop is reading it right now, maybe from before this mail; read again after it.
        $this->lines[$id]['dirty_at'] = $r['busy'] ? microtime(true) : null;
    }

    private function failed(int $id): void
    {
        $line = &$this->lines[$id];
        $line['state'] = 'reconnecting';
        $line['retry_at'] = microtime(true) + self::BACKOFF[min($line['failures'], count(self::BACKOFF) - 1)];
        $line['failures']++;
        unset($line);
        $this->report();
    }

    private function closeAll(): void
    {
        foreach ($this->lines as $line) {
            $line['watch']?->close();
        }
        $this->lines = [];
        try {
            Cache::forget(self::CACHE_KEY);
        } catch (Throwable) {
            // The database may be what stopped the watcher; the status expires by itself in 3 minutes.
        }
    }

    private function report(): void
    {
        try {
            Cache::put(self::CACHE_KEY, [
                'at' => now()->toIso8601String(),
                'accounts' => array_map(fn ($l) => ['state' => $l['state'], 'note' => $l['note']], $this->lines),
            ], 180);
        } catch (Throwable) {
            // The status board is a nicety; watching goes on without it.
        }
    }

    /** What, when changed, means the line must be opened again: server, user, password. */
    private static function fingerprint(MailAccount $account): string
    {
        return sha1(implode('|', [$account->imap_host, $account->imap_port, $account->imap_security, $account->username, (string) $account->secret]));
    }
}
