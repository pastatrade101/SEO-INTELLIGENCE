<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Mailbox\ActionRefused;
use App\Mailbox\Actions;
use App\Mailbox\MailError;
use App\Mailbox\Outbox;
use App\Mailbox\Reader;
use App\Mailbox\SealException;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use App\Models\MailAttachment;
use App\Models\MailFolder;
use App\Models\MailMessage;
use App\Models\MailThread;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Collection;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;
use Symfony\Component\HttpFoundation\Response;

/**
 * Admin → Mail: the inbox. Every portal admin reads every mailbox (the
 * portal has one team). Opening a conversation marks it read, here and on
 * the server. Writing and replying: MailSendController.
 */
class MailController extends Controller
{
    public function index(Request $request, Reader $reader): InertiaResponse
    {
        $filters = $request->validate([
            'box' => ['nullable', Rule::in([...Reader::BOXES, 'outbox'])],
            'account' => ['nullable', 'integer'],
            'folder' => ['nullable', 'integer'],
            'q' => ['nullable', 'string', 'max:200'],
            'unread' => ['nullable', 'boolean'],
            'cursor' => ['nullable', 'string', 'max:200'],
            'thread' => ['nullable', 'integer'],
            'images' => ['nullable', 'string', 'max:50'],
        ]);
        $box = $filters['box'] ?? 'inbox';
        $userId = (int) $request->user()->id;

        $thread = null;
        if (! empty($filters['thread']) && ($t = MailThread::find($filters['thread']))) {
            $unread = MailMessage::where('mail_thread_id', $t->id)->where('seen', false)->where('outbound', false)->get();
            if ($unread->isNotEmpty()) {
                Actions::apply($unread, 'read');
                $t->refresh();
            }
            $thread = $reader->thread($t, $filters['images'] ?? null, $userId);
        }

        return Inertia::render('Admin/Mail/Inbox', [
            'overview' => $reader->overview($userId),
            'list' => $box === 'outbox' ? ['threads' => [], 'next_cursor' => null] : $reader->threads([
                'box' => $box,
                'account_id' => $filters['account'] ?? null,
                'folder_id' => $filters['folder'] ?? null,
                'q' => $filters['q'] ?? null,
                'unread' => $filters['unread'] ?? null,
                'cursor' => $filters['cursor'] ?? null,
                'limit' => 40,
            ]),
            'thread' => $thread,
            'outbox' => $box === 'outbox' ? Outbox::listFor($userId) : null,
            'compose' => [
                'senders' => MailAccount::orderByDesc('is_default')->orderBy('display_name')->get()->filter(fn ($a) => $a->canSend())
                    ->map(fn ($a) => ['id' => (string) $a->id, 'display_name' => $a->display_name, 'email_address' => $a->email_address, 'signature_text' => (string) $a->signature_text, 'is_default' => (bool) $a->is_default])->values(),
                'own' => MailAccount::pluck('email_address')->map(fn ($e) => strtolower($e))->values(),
                'undo_seconds' => max(0, (int) config('mailbox.undo_seconds', 10)),
                'sending_on' => (bool) config('mailbox.send'),
                'max_file' => Outbox::MAX_FILE,
                'max_total' => Outbox::MAX_TOTAL,
                'blocked' => Outbox::BLOCKED,
            ],
            'filters' => [
                'box' => $box,
                'account' => isset($filters['account']) ? (string) $filters['account'] : null,
                'folder' => isset($filters['folder']) ? (string) $filters['folder'] : null,
                'q' => $filters['q'] ?? '',
                'unread' => (bool) ($filters['unread'] ?? false),
                'cursor' => $filters['cursor'] ?? null,
            ],
            'sync' => ['on' => Syncer::enabled()],
            'routes' => [
                'index' => route('admin.mail.index'),
                'actions' => route('admin.mail.actions'),
                'sync' => route('admin.mail.sync'),
                'accounts' => route('admin.mail.accounts.index'),
                'attachment' => route('admin.mail.attachments.show', ['attachment' => '__ID__']),
                'status' => route('admin.mail.threads.update', ['thread' => '__ID__']),
                'send' => route('admin.mail.send'),
                'drafts' => route('admin.mail.drafts.store'),
                'draft' => route('admin.mail.drafts.destroy', ['outbox' => '__ID__']),
                'uploads' => route('admin.mail.uploads'),
                'contacts' => route('admin.mail.contacts'),
                'outbox' => route('admin.mail.outbox'),
                'undo' => route('admin.mail.outbox.undo', ['outbox' => '__ID__']),
                'retry' => route('admin.mail.outbox.retry', ['outbox' => '__ID__']),
                'cancel' => route('admin.mail.outbox.cancel', ['outbox' => '__ID__']),
            ],
        ]);
    }

    public function action(Request $request): RedirectResponse
    {
        $v = $request->validate([
            'action' => ['required', Rule::in(Actions::ACTIONS)],
            'thread_ids' => ['array', 'max:200'],
            'thread_ids.*' => ['integer'],
            'message_ids' => ['array', 'max:500'],
            'message_ids.*' => ['integer'],
            'target_folder_id' => ['nullable', 'integer'],
        ]);
        $messages = self::messages($v);
        try {
            $n = Actions::apply($messages, $v['action'], isset($v['target_folder_id']) ? MailFolder::find($v['target_folder_id']) : null);
        } catch (ActionRefused $e) {
            return back()->withErrors(['mail' => $e->getMessage()]);
        }
        $done = ['read' => 'Marked read', 'unread' => 'Marked unread', 'flag' => 'Flagged', 'unflag' => 'Flag removed', 'archive' => 'Archived',
            'trash' => 'Moved to Trash', 'spam' => 'Moved to Junk', 'not_spam' => 'Moved to the inbox', 'move' => 'Moved', 'delete' => 'Deleted for good'][$v['action']];

        return back()->with('notice', $n === 0 ? 'Nothing to change.' : $done.' ('.$n.' '.($n === 1 ? 'message' : 'messages').'). The mail server gets the change within a minute.');
    }

    public function update(Request $request, MailThread $thread): RedirectResponse
    {
        $v = $request->validate(['status' => ['required', Rule::in(['open', 'pending', 'closed'])]]);
        $thread->forceFill(['status' => $v['status']])->save();

        return back();
    }

    /** "Check now": every mailbox's turn comes up within a minute. */
    public function sync(): RedirectResponse
    {
        MailAccount::whereIn('status', ['connected', 'pending', 'error'])->whereNotNull('secret')->update(['next_sync_at' => now()]);

        return back()->with('notice', Syncer::enabled() ? 'Checking for new mail. It shows within a minute.' : 'Reading mailboxes is turned off on this server (MAILBOX_SYNC=off).');
    }

    public function attachment(MailAttachment $attachment, Reader $reader): Response
    {
        try {
            $file = $reader->attachment($attachment);
        } catch (MailError|SealException $e) {
            abort(409, $e->getMessage());
        }

        return self::download($file);
    }

    /** An attachment as a download: never shown inside the portal's own pages. */
    public static function download(array $file): Response
    {
        $name = str_replace(['"', "\r", "\n", '\\', '/'], '', $file['filename']) ?: 'attachment';

        return response($file['bytes'], 200, [
            'Content-Type' => 'application/octet-stream',
            'Content-Disposition' => 'attachment; filename="'.preg_replace('/[^\x20-\x7E]/', '_', $name)."\"; filename*=UTF-8''".rawurlencode($name),
            'X-Content-Type' => $file['content_type'],
            'X-Content-Type-Options' => 'nosniff',
            'Cache-Control' => 'private, no-store',
            'Content-Security-Policy' => "default-src 'none'; sandbox",
        ]);
    }

    /** The messages of the given conversations and message ids. */
    public static function messages(array $v): Collection
    {
        $threadIds = array_map('intval', $v['thread_ids'] ?? []);
        $messageIds = array_map('intval', $v['message_ids'] ?? []);
        if ($threadIds === [] && $messageIds === []) {
            return collect();
        }

        return MailMessage::where(fn ($q) => $q->whereIn('mail_thread_id', $threadIds)->orWhereIn('id', $messageIds))->get();
    }
}
