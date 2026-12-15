<?php

namespace App\Mailbox;

use App\Mailbox\Provider\MailSession;
use App\Models\MailAccount;
use App\Models\MailAction;
use App\Models\MailFolder;
use App\Models\MailLocation;
use App\Models\MailMessage;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;

/**
 * Read, unread, flag, archive, junk, trash, move and delete. The change
 * shows here at once; the server gets it on the next pass (within a minute),
 * and until then the server's older state does not undo it.
 */
final class Actions
{
    public const ACTIONS = ['read', 'unread', 'flag', 'unflag', 'archive', 'trash', 'spam', 'not_spam', 'move', 'delete'];

    private const FLAGS = [
        'read' => ['seen', true, '\\Seen'], 'unread' => ['seen', false, '\\Seen'],
        'flag' => ['flagged', true, '\\Flagged'], 'unflag' => ['flagged', false, '\\Flagged'],
        // Set by sending a reply (Outbox), never asked for directly.
        'answered' => ['answered', true, '\\Answered'],
    ];

    private const TARGET = ['archive' => 'archive', 'trash' => 'trash', 'spam' => 'junk', 'not_spam' => 'inbox'];

    /**
     * @param  Collection<int, MailMessage>  $messages  already checked to be the person's
     * @return int how many messages changed
     *
     * @throws ActionRefused
     */
    public static function apply(Collection $messages, string $action, ?MailFolder $target = null): int
    {
        if ($messages->isEmpty()) {
            return 0;
        }
        if (! in_array($action, self::ACTIONS, true)) {
            throw new ActionRefused('unknown_action', 'That is not something this mailbox can do.');
        }

        return DB::transaction(function () use ($messages, $action, $target) {
            $messages->load('locations.folder', 'account.folders');
            $changed = 0;
            $threads = [];
            foreach ($messages as $m) {
                $account = $m->account;
                if (isset(self::FLAGS[$action])) {
                    [$field, $value] = self::FLAGS[$action];
                    if ($m->{$field} !== $value) {
                        foreach ($m->locations->whereNotNull('uid') as $loc) {
                            self::queue($account, $loc, $m, $action);
                        }
                        $m->forceFill([$field => $value, 'pending_until' => now()->addMinutes(10)])->save();
                        $changed++;
                    }
                } elseif ($action === 'delete') {
                    if ($m->locations->isEmpty() || $m->locations->contains(fn ($l) => $l->folder->special_use !== 'trash')) {
                        throw new ActionRefused('not_in_trash', 'Only messages in Trash can be deleted for good. Move them to Trash first.');
                    }
                    foreach ($m->locations as $loc) {
                        if ($loc->uid !== null) {
                            self::queue($account, $loc, $m, 'delete');
                        }
                        $loc->delete();
                    }
                    $m->delete();
                    $changed++;
                } else {
                    $to = $action === 'move' ? $target : $account->folder(self::TARGET[$action]);
                    if ($to === null || $to->mail_account_id !== $account->id) {
                        throw new ActionRefused('no_folder', $action === 'move' ? 'Choose a folder of the same mailbox.' : 'This mailbox has no '.self::TARGET[$action].' folder.');
                    }
                    $moved = false;
                    foreach ($m->locations as $loc) {
                        if ($loc->mail_folder_id === $to->id) {
                            continue;
                        }
                        if ($loc->uid !== null) {
                            self::queue($account, $loc, $m, 'move', $to);
                        }
                        $loc->forceFill(['mail_folder_id' => $to->id, 'uid' => null])->save();
                        $moved = true;
                    }
                    if ($moved) {
                        $m->forceFill(['pending_until' => now()->addMinutes(10)])->save();
                        $changed++;
                    }
                }
                $threads[] = $m->mail_thread_id;
            }
            Threads::refresh($threads);
            MailAccount::whereIn('id', $messages->pluck('mail_account_id')->unique())->where('status', 'connected')->update(['next_sync_at' => now()]);

            return $changed;
        });
    }

    /** Writes waiting changes to the server. Called at the start of each pass. */
    public static function flush(MailAccount $account, MailSession $session): void
    {
        $pending = MailAction::with('folder', 'target')->where('mail_account_id', $account->id)->where('status', 'pending')->orderBy('id')->get();
        foreach ($pending->groupBy(fn ($a) => $a->mail_folder_id.'|'.$a->action.'|'.$a->target_folder_id) as $group) {
            $first = $group->first();
            $uids = $group->pluck('uid')->unique()->values()->all();
            try {
                $session->open($first->folder->path, true);
                match ($first->action) {
                    'read', 'unread', 'flag', 'unflag', 'answered' => $session->store($uids, [self::FLAGS[$first->action][2]], self::FLAGS[$first->action][1]),
                    'move' => $session->move($uids, (string) $first->target?->path),
                    'delete' => $session->expunge($uids),
                };
                MailAction::whereIn('id', $group->pluck('id'))->delete();
                $done = $group->pluck('mail_message_id')->filter()->unique();
                $stillWaiting = MailAction::whereIn('mail_message_id', $done)->where('status', 'pending')->pluck('mail_message_id');
                // Flag changes are on the server now; moves stay pending until the new folder is read.
                if (in_array($first->action, ['read', 'unread', 'flag', 'unflag', 'answered'], true)) {
                    MailMessage::whereIn('id', $done->diff($stillWaiting))
                        ->whereDoesntHave('locations', fn ($q) => $q->whereNull('uid'))
                        ->update(['pending_until' => null]);
                }
            } catch (MailError $e) {
                if ($e->kind !== 'server') {
                    throw $e;
                }
                foreach ($group as $a) {
                    $a->attempts++;
                    $a->error = mb_substr($e->getMessage(), 0, 300);
                    if ($a->attempts >= 5) {
                        $a->status = 'failed';
                        MailMessage::whereKey($a->mail_message_id)->update(['pending_until' => null]);
                        Log::warning('mail: a change could not be written to the server', ['account' => $account->id, 'action' => $a->action]);
                    }
                    $a->save();
                }
            }
        }
    }

    private static function queue(MailAccount $account, MailLocation $loc, MailMessage $m, string $action, ?MailFolder $target = null): void
    {
        MailAction::create([
            'mail_account_id' => $account->id,
            'mail_folder_id' => $loc->mail_folder_id,
            'mail_message_id' => $m->id,
            'uid' => $loc->uid,
            'action' => $action,
            'target_folder_id' => $target?->id,
        ]);
    }
}
