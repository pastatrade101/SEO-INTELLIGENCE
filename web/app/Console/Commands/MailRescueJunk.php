<?php

namespace App\Console\Commands;

use App\Mailbox\JunkRescue;
use App\Mailbox\MailError;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Sealer;
use App\Mailbox\SealException;
use App\Models\MailAccount;
use App\Models\MailLocation;
use App\Models\MailMessage;
use Illuminate\Console\Command;

/**
 * The site's own form mail already sitting in Junk goes back to the inbox
 * (the sync does this for new mail; see JunkRescue). Each candidate is read
 * from the server again, without marking it read, to check the server's
 * Authentication-Results; the move is written by the next mail:sync, within
 * a couple of minutes. Prints counts only.
 */
class MailRescueJunk extends Command
{
    protected $signature = 'mail:rescue-junk {--days=14 : Only mail received in this many days}';

    protected $description = 'Mail module: move the site\'s own form mail out of Junk';

    public function handle(MailProvider $provider, Sealer $sealer): int
    {
        if (! JunkRescue::enabled()) {
            $this->line('mail rescue: off (MAILBOX_RESCUE_FROM is empty)');

            return self::SUCCESS;
        }
        $days = max(1, (int) $this->option('days'));
        $found = $moved = $kept = 0;
        $failed = false;

        foreach (MailAccount::with('folders')->where('status', 'connected')->whereNotNull('secret')->get() as $account) {
            $junk = $account->folder('junk');
            if ($junk === null) {
                continue;
            }
            $uids = MailLocation::query()
                ->where('mail_folder_id', $junk->id)->whereNotNull('uid')
                ->whereHas('message', fn ($q) => $q->whereIn('from_address', JunkRescue::senders())->where('received_at', '>=', now()->subDays($days)))
                ->pluck('mail_message_id', 'uid')->all();
            if ($uids === []) {
                continue;
            }
            $found += count($uids);

            $session = null;
            try {
                $session = $provider->connect($account->imapServer(), $sealer->open((string) $account->secret, $account->id));
                $session->open($junk->path);
                $rows = $session->fetch(array_keys($uids));
            } catch (SealException|MailError $e) {
                $this->error("mail rescue: mailbox {$account->id} could not be read: {$e->getMessage()}");
                $failed = true;

                continue;
            } finally {
                $session?->close();
            }

            $messages = MailMessage::whereIn('id', array_values($uids))->get()->keyBy('id');
            foreach ($uids as $uid => $id) {
                $message = $messages[$id] ?? null;
                $raw = $rows[$uid]['raw'] ?? null;
                if ($message !== null && is_string($raw) && JunkRescue::rescue($message, $raw)) {
                    $moved++;
                } else {
                    $kept++;
                }
            }
        }

        $this->line(sprintf('mail rescue: found=%d moved=%d kept=%d', $found, $moved, $kept));

        return $failed ? self::FAILURE : self::SUCCESS;
    }
}
