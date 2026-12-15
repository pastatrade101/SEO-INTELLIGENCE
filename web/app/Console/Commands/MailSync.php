<?php

namespace App\Console\Commands;

use App\Mailbox\Syncer;
use App\Models\MailAccount;
use Illuminate\Console\Command;

/**
 * Reads the mailboxes whose turn it is (each every MAILBOX_SYNC_MINUTES, a
 * failing one less often) and writes changes made in the portal back to the
 * server. Run every minute by the web container's loop
 * (deployment/docker/web-entrypoint.sh). MAILBOX_SYNC=off turns it off.
 * Prints counts only.
 */
class MailSync extends Command
{
    protected $signature = 'mail:sync {--account= : Read this mailbox now, whatever its turn}';

    protected $description = 'Mail module: read the mailboxes that are due and write back changes';

    public function handle(Syncer $syncer): int
    {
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
