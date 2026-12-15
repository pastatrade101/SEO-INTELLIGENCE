<?php

namespace App\Console\Commands;

use App\Mailbox\Outbox;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use Illuminate\Console\Command;

/**
 * Reads the mailboxes whose turn it is (each every MAILBOX_SYNC_MINUTES, a
 * failing one less often) and writes changes made in the portal back to the
 * server, and sends anything the always-on mail:idle process has not (and
 * tidies old attachments). Run every minute by the web container's loop
 * (deployment/docker/web-entrypoint.sh). MAILBOX_SYNC=off turns it off.
 * Prints counts only.
 */
class MailSync extends Command
{
    protected $signature = 'mail:sync {--account= : Read this mailbox now, whatever its turn}';

    protected $description = 'Mail module: read the mailboxes that are due and write back changes';

    public function handle(Syncer $syncer, Outbox $outbox): int
    {
        // Sending normally goes out within seconds (mail:idle); this is the backstop if that process is down.
        if (config('mailbox.send')) {
            $r = $outbox->deliverDue();
            if ($r['sent'] + $r['retrying'] + $r['failed'] > 0) {
                $this->line(sprintf('mail send: sent=%d retrying=%d failed=%d', $r['sent'], $r['retrying'], $r['failed']));
            }
        }
        $outbox->clean();
        if (! Syncer::enabled()) {
            $this->line('mail: off (MAILBOX_SYNC=off)');

            return self::SUCCESS;
        }
        if ($id = $this->option('account')) {
            $account = MailAccount::find((int) $id);
            if ($account === null || $account->secret === null) {
                $this->error('No such mailbox, or it has no password yet.');

                return self::FAILURE;
            }
            $r = $syncer->sync($account);
            $this->line(sprintf('mail: mailbox %d added=%d%s', $account->id, $r['added'], $r['busy'] ? ' (already being read)' : ($r['error'] ? ' error' : '')));

            return $r['error'] === null ? self::SUCCESS : self::FAILURE;
        }
        $sum = $syncer->runDue();
        if ($sum['accounts'] > 0) {
            $this->line(sprintf('mail: mailboxes=%d added=%d errors=%d', $sum['accounts'], $sum['added'], $sum['errors']));
        }

        return self::SUCCESS;
    }
}
