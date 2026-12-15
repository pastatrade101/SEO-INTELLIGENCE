<?php

namespace App\Console\Commands;

use App\Mailbox\Idler;
use App\Mailbox\Outbox;
use App\Mailbox\Syncer;
use Illuminate\Console\Command;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * The mail module's always-on process. Instant mail: keeps an IMAP IDLE line
 * open to each connected inbox and reads a mailbox the moment new mail lands
 * (App\Mailbox\Idler). Sending: every couple of seconds, sends the messages
 * whose "Undo send" wait is over and keeps the Sent and Drafts copies in step
 * (App\Mailbox\Outbox). Runs for --seconds (default 6 hours), then exits so
 * the web container's loop (deployment/docker/web-entrypoint.sh) starts it
 * fresh. MAILBOX_IDLE=off / MAILBOX_SYNC=off stop the watching, MAILBOX_SEND=off
 * the sending; with both off it waits --off-wait seconds and exits.
 */
class MailIdle extends Command
{
    protected $signature = 'mail:idle {--seconds=21600 : How long to run before exiting} {--off-wait=300 : Seconds to wait when turned off}';

    protected $description = 'Mail module: watch the inboxes (IMAP IDLE) and send queued mail';

    private bool $stop = false;

    private float $quietUntil = 0;

    public function handle(Idler $idler, Outbox $outbox): int
    {
        $watch = Syncer::enabled() && (bool) config('mailbox.idle');
        $send = (bool) config('mailbox.send');
        if (! $watch && ! $send) {
            $this->line('mail idle: off (MAILBOX_IDLE / MAILBOX_SYNC / MAILBOX_SEND)');
            sleep(max(0, (int) $this->option('off-wait')));

            return self::SUCCESS;
        }
        if (function_exists('pcntl_async_signals')) {
            pcntl_async_signals(true);
            pcntl_signal(SIGTERM, fn () => $this->stop = true);
            pcntl_signal(SIGINT, fn () => $this->stop = true);
        }
        $seconds = max(1, (int) $this->option('seconds'));
        $work = $send ? fn () => $this->deliver($outbox) : null;
        if ($watch) {
            $this->line('mail idle: watching'.($send ? ' and sending' : ''));
            $idler->run($seconds, fn () => $this->stop, $work);
        } else {
            $this->line('mail idle: sending only');
            $end = microtime(true) + $seconds;
            while (microtime(true) < $end && ! $this->stop) {
                $work();
                usleep(2_000_000);
            }
        }
        $this->line('mail idle: stopped');

        return self::SUCCESS;
    }

    private function deliver(Outbox $outbox): void
    {
        try {
            $r = $outbox->deliverDue();
            if ($r['sent'] + $r['retrying'] + $r['failed'] > 0) {
                $this->line(sprintf('mail send: sent=%d retrying=%d failed=%d', $r['sent'], $r['retrying'], $r['failed']));
            }
        } catch (Throwable $e) {
            // The database away for a moment: say so at most once a minute.
            if (microtime(true) >= $this->quietUntil) {
                Log::error('mail: the send round failed', ['error' => $e::class.': '.mb_substr($e->getMessage(), 0, 300)]);
                $this->quietUntil = microtime(true) + 60;
            }
        }
    }
}
