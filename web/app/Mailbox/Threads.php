<?php

namespace App\Mailbox;

use App\Models\MailAccount;
use App\Models\MailMessage;
use App\Models\MailThread;
use Illuminate\Support\Facades\DB;

/**
 * Conversations from headers only: a message joins the conversation of the
 * messages it names (In-Reply-To, References) and of the messages that name
 * it, so a reply that arrives before its parent still finds it. When a
 * message links two conversations, they become one.
 */
final class Threads
{
    /** @param  list<string>  $refs */
    public static function place(MailAccount $account, string $key, array $refs): MailThread
    {
        $ids = [];
        if ($refs !== []) {
            $ids = MailMessage::where('mail_account_id', $account->id)->whereIn('message_key', $refs)->pluck('mail_thread_id')->all();
        }
        $children = DB::table('mail_refs')->where('mail_account_id', $account->id)->where('ref_key', $key)->pluck('mail_message_id')->all();
        if ($children !== []) {
            $ids = array_merge($ids, MailMessage::whereIn('id', $children)->pluck('mail_thread_id')->all());
        }
        $ids = array_values(array_unique(array_map('intval', $ids)));
        sort($ids);

        if ($ids === []) {
            return MailThread::create(['mail_account_id' => $account->id]);
        }
        $keep = $ids[0];
        $others = array_slice($ids, 1);
        if ($others !== []) {
            MailMessage::whereIn('mail_thread_id', $others)->update(['mail_thread_id' => $keep]);
            MailThread::whereIn('id', $others)->delete();
        }

        return MailThread::findOrFail($keep);
    }

    /** Recounts conversations from their messages; one with no messages left goes. */
    public static function refresh(array $threadIds): void
    {
        foreach (array_unique($threadIds) as $id) {
            $thread = MailThread::find($id);
            if ($thread === null) {
                continue;
            }
            $messages = MailMessage::where('mail_thread_id', $id)->orderBy('received_at')->orderBy('id')
                ->get(['id', 'subject', 'snippet', 'from_name', 'from_address', 'to_list', 'received_at', 'seen', 'flagged', 'outbound', 'draft', 'monitor_test', 'has_attachments']);
            if ($messages->isEmpty()) {
                $thread->delete();

                continue;
            }
            $first = $messages->first();
            $last = $messages->last();
            // One entry per address, by name when any message gives one (a reply sent "to amina@…" is still Amina).
            $byAddress = [];
            foreach ($messages as $m) {
                $list = $m->outbound ? array_map(fn ($a) => [$a['name'] ?? '', $a['address'] ?? ''], (array) $m->to_list) : [[$m->from_name, $m->from_address]];
                foreach ($list as [$name, $address]) {
                    $name = (string) $name;
                    $address = (string) $address;
                    $key = $address !== '' ? mb_strtolower($address) : $name;
                    if ($key === '') {
                        continue;
                    }
                    if (! isset($byAddress[$key]) || ($byAddress[$key] === $address && $name !== '')) {
                        $byAddress[$key] = $name !== '' ? $name : $address;
                    }
                }
            }
            $people = array_values(array_unique(array_values($byAddress)));
            $subject = Mime::baseSubject($first->subject);
            $thread->forceFill([
                'subject' => mb_substr($subject !== '' ? $subject : '(no subject)', 0, 500),
                'snippet' => mb_substr((string) $last->snippet, 0, 300),
                'participants' => array_slice($people, 0, 6),
                'message_count' => $messages->count(),
                'unread_count' => $messages->filter(fn ($m) => ! $m->seen && ! $m->outbound && ! $m->draft)->count(),
                'flagged' => $messages->contains(fn ($m) => $m->flagged),
                'has_attachments' => $messages->contains(fn ($m) => $m->has_attachments),
                'last_message_at' => $last->received_at,
                'kind' => $messages->every(fn ($m) => $m->monitor_test) ? 'test' : 'mail',
            ])->save();
        }
    }
}
