<?php

namespace App\Mailbox;

use App\Mailbox\Provider\MailProvider;
use App\Models\MailAccount;
use App\Models\MailAttachment;
use App\Models\MailFolder;
use App\Models\MailMessage;
use App\Models\MailOutbox;
use App\Models\MailThread;
use App\Models\User;
use Carbon\CarbonImmutable;
use DateTimeInterface;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Support\Facades\DB;

/**
 * What the admin pages and the phone app show, in one snake_case shape (the
 * Makutano Sites app's contract). No server name, username or password is
 * ever in it. The weekly SITE MONITOR TEST mail shows only under box=tests.
 */
final class Reader
{
    public const BOXES = ['inbox', 'sent', 'drafts', 'archive', 'junk', 'trash', 'flagged', 'assigned', 'all', 'tests'];

    private const FOLDER_BOXES = ['inbox', 'sent', 'drafts', 'archive', 'junk', 'trash'];

    public function __construct(private readonly MailProvider $provider, private readonly Sealer $sealer) {}

    /** Mailboxes, their folders with counts, and the person's outbox counts. */
    public function overview(?int $userId = null): array
    {
        $accounts = MailAccount::with('folders')->orderByDesc('is_default')->orderBy('display_name')->get();
        $counts = DB::table('mail_locations as l')
            ->join('mail_messages as m', 'm.id', '=', 'l.mail_message_id')
            ->where('m.monitor_test', false)
            ->groupBy('l.mail_folder_id')
            ->selectRaw('l.mail_folder_id as folder_id, count(*) as total, sum(case when m.seen = ? and m.outbound = ? then 1 else 0 end) as unread', [false, false])
            ->get()->keyBy('folder_id');
        $tests = MailThread::where('kind', 'test')->count();

        $folders = [];
        $unreadByAccount = [];
        foreach ($accounts as $a) {
            foreach ($a->folders->sortBy(fn ($f) => [array_search($f->special_use, [...self::FOLDER_BOXES, null], true), $f->name]) as $f) {
                $c = $counts[$f->id] ?? null;
                $unread = (int) ($c->unread ?? 0);
                if ($f->special_use === 'inbox') {
                    $unreadByAccount[$a->id] = ($unreadByAccount[$a->id] ?? 0) + $unread;
                }
                $folders[] = [
                    'id' => (string) $f->id,
                    'account_id' => (string) $a->id,
                    'name' => $f->name,
                    'path' => $f->path,
                    'special_use' => $f->special_use,
                    'total' => (int) ($c->total ?? 0),
                    'unread' => $unread,
                ];
            }
        }

        return [
            'accounts' => $accounts->map(fn ($a) => self::account($a, $unreadByAccount[$a->id] ?? 0))->values()->all(),
            'folders' => $folders,
            'can_send' => $accounts->contains(fn ($a) => $a->canSend()),
            'outbox' => Outbox::counts($userId),
            'tests' => $tests,
        ];
    }

    public static function account(MailAccount $a, int $unread = 0): array
    {
        return [
            'id' => (string) $a->id,
            'display_name' => $a->display_name,
            'email_address' => $a->email_address,
            'status' => $a->status,
            'last_synced_at' => self::iso($a->last_synced_at),
            'last_error' => $a->status === 'error' ? $a->last_error : null,
            'unread' => $unread,
            'can_send' => $a->canSend(),
            'is_default' => (bool) $a->is_default,
            'syncing' => $a->sync_lease_until !== null && $a->sync_lease_until->isFuture(),
            'signature_text' => (string) ($a->signature_text ?? ''),
        ];
    }

    /** Unread conversations in the inboxes (the menu badge). */
    public static function unreadCount(): int
    {
        return (int) MailThread::where('kind', 'mail')->where('unread_count', '>', 0)
            ->whereHas('messages.folders', fn ($f) => $f->where('special_use', 'inbox'))->count();
    }

    /**
     * Conversations, newest first, with cursor paging.
     *
     * @param  array{box?: ?string, account_id?: mixed, folder_id?: mixed, q?: ?string, from?: ?string, subject?: ?string,
     *   unread?: mixed, flagged?: mixed, has_attachments?: mixed, status?: ?string, cursor?: ?string, limit?: mixed}  $f
     * @return array{threads: list<array>, next_cursor: ?string}
     */
    public function threads(array $f): array
    {
        $box = in_array($f['box'] ?? null, self::BOXES, true) ? $f['box'] : 'inbox';
        $limit = max(1, min(100, (int) ($f['limit'] ?? 40)));
        $q = MailThread::query()->with('account:id,display_name,email_address')
            ->where('kind', $box === 'tests' ? 'test' : 'mail');

        if (filled($f['account_id'] ?? null)) {
            $q->where('mail_account_id', (int) $f['account_id']);
        }
        if (filled($f['folder_id'] ?? null)) {
            $q->whereHas('messages.locations', fn ($l) => $l->where('mail_folder_id', (int) $f['folder_id']));
        } elseif (in_array($box, self::FOLDER_BOXES, true)) {
            $q->whereHas('messages.folders', fn ($l) => $l->where('special_use', $box));
        } elseif ($box === 'flagged') {
            $q->where('flagged', true);
        } elseif ($box === 'assigned') {
            $q->whereRaw('1 = 0');
        }
        if (self::truthy($f['unread'] ?? null)) {
            $q->where('unread_count', '>', 0);
        }
        if (self::truthy($f['flagged'] ?? null)) {
            $q->where('flagged', true);
        }
        if (self::truthy($f['has_attachments'] ?? null)) {
            $q->where('has_attachments', true);
        }
        if (in_array($f['status'] ?? null, ['open', 'pending', 'closed'], true)) {
            $q->where('status', $f['status']);
        }
        if (filled($f['subject'] ?? null)) {
            $q->whereLike('subject', '%'.self::like($f['subject']).'%');
        }
        if (filled($f['from'] ?? null)) {
            $from = '%'.self::like($f['from']).'%';
            $q->whereHas('messages', fn ($m) => $m->where(fn ($w) => $w->whereLike('from_address', $from)->orWhereLike('from_name', $from)));
        }
        if (filled($words = trim((string) ($f['q'] ?? '')))) {
            foreach (array_slice(preg_split('/\s+/', $words), 0, 6) as $word) {
                $like = '%'.self::like($word).'%';
                $q->where(fn (Builder $w) => $w->whereLike('subject', $like)
                    ->orWhereHas('messages', fn ($m) => $m->where(fn ($mm) => $mm
                        ->whereLike('from_name', $like)->orWhereLike('from_address', $like)
                        ->orWhereLike('subject', $like)->orWhereLike('body_text', $like)))
                    ->orWhereHas('messages.attachments', fn ($a) => $a->whereLike('filename', $like)));
            }
        }
        if (($c = self::decodeCursor($f['cursor'] ?? null)) !== null) {
            [$at, $id] = $c;
            $q->where(fn ($w) => $w->where('last_message_at', '<', $at)->orWhere(fn ($e) => $e->where('last_message_at', $at)->where('id', '<', $id)));
        }

        $rows = $q->orderByDesc('last_message_at')->orderByDesc('id')->limit($limit + 1)->get();
        $more = $rows->count() > $limit;
        $rows = $rows->take($limit);
        $last = $rows->last();

        return [
            'threads' => $rows->map(fn ($t) => self::threadRow($t))->values()->all(),
            'next_cursor' => $more && $last ? self::encodeCursor($last) : null,
        ];
    }

    public static function threadRow(MailThread $t): array
    {
        return [
            'id' => (string) $t->id,
            'account_id' => (string) $t->mail_account_id,
            'account_address' => $t->account?->email_address,
            'account_name' => $t->account?->display_name,
            'subject' => $t->subject,
            'snippet' => $t->snippet,
            'participants' => array_values((array) $t->participants),
            'message_count' => $t->message_count,
            'unread_count' => $t->unread_count,
            'flagged' => (bool) $t->flagged,
            'has_attachments' => (bool) $t->has_attachments,
            'last_message_at' => self::iso($t->last_message_at),
            'status' => $t->status,
            'assigned_user_id' => null,
            'assigned_name' => null,
            'links' => 0,
            'kind' => $t->kind,
        ];
    }

    /**
     * One conversation, oldest message first. $images: "all" or message ids whose
     * pictures to show. With the person's id: their drafts and messages on their
     * way in it.
     */
    public function thread(MailThread $t, ?string $images = null, ?int $userId = null): array
    {
        $t->loadMissing('account');
        $show = $images === 'all' ? 'all' : array_filter(explode(',', (string) $images));
        $messages = MailMessage::with(['attachments', 'folders'])->where('mail_thread_id', $t->id)
            ->orderBy('received_at')->orderBy('id')->get();
        // Copies of portal drafts in the Drafts folder: the current one points at its draft
        // (to continue it); older or already-sent ones are hidden until the server drops them.
        $draftKeys = $messages->where('draft', true)->pluck('message_key')->all();
        $draftRows = $draftKeys === [] ? collect() : MailOutbox::whereIn('draft_key', $draftKeys)->get(['id', 'draft_key', 'status', 'user_id'])->keyBy('draft_key');
        $messages = $messages->reject(fn ($m) => $m->draft && (str_starts_with((string) $m->message_key, 'draft.') && ! isset($draftRows[$m->message_key])
            || (isset($draftRows[$m->message_key]) && $draftRows[$m->message_key]->status !== 'draft')))->values();
        $own = Outbox::forThread($t, $userId);

        return [
            'thread' => [
                ...self::threadRow($t),
                'messages' => $messages->map(function (MailMessage $m) use ($show, $draftRows, $userId) {
                    $shown = $m->remote_images > 0 && ($show === 'all' || in_array((string) $m->id, (array) $show, true));
                    $html = $m->body_html !== null && $shown ? Sanitizer::showImages($m->body_html) : $m->body_html;

                    return [
                        'id' => (string) $m->id,
                        'from_name' => $m->from_name,
                        'from_address' => $m->from_address,
                        'to' => array_values((array) $m->to_list),
                        'cc' => array_values((array) $m->cc_list),
                        'bcc' => array_values((array) $m->bcc_list),
                        'reply_to' => array_values((array) $m->reply_to_list),
                        'subject' => $m->subject,
                        'sent_at' => self::iso($m->sent_at),
                        'received_at' => self::iso($m->received_at),
                        'body_text' => (string) $m->body_text,
                        'html' => $html,
                        'remote_images' => $m->remote_images,
                        'images_shown' => $shown,
                        'outbound' => (bool) $m->outbound,
                        'draft' => (bool) $m->draft,
                        'outbox_draft_id' => isset($draftRows[$m->message_key]) && $userId !== null && (int) $draftRows[$m->message_key]->user_id === $userId ? (string) $draftRows[$m->message_key]->id : null,
                        'seen' => (bool) $m->seen,
                        'flagged' => (bool) $m->flagged,
                        'monitor_test' => (bool) $m->monitor_test,
                        'folders' => $m->folders->map(fn (MailFolder $f) => ['id' => (string) $f->id, 'name' => $f->name, 'special_use' => $f->special_use])->values()->all(),
                        'attachments' => $m->attachments->map(fn (MailAttachment $a) => [
                            'id' => (string) $a->id, 'filename' => $a->filename, 'content_type' => $a->content_type,
                            'size_bytes' => $a->size_bytes, 'inline' => (bool) $a->inline,
                        ])->values()->all(),
                    ];
                })->values()->all(),
            ],
            'links' => [],
            'notes' => [],
            'outbox' => $own['pending'],
            'drafts' => $own['drafts'],
            'suggestions' => [],
            'can_send' => (bool) $t->account?->canSend(),
        ];
    }

    /**
     * An attachment's bytes, read from the mail server now.
     *
     * @return array{filename: string, content_type: string, bytes: string}
     *
     * @throws MailError|SealException
     */
    public function attachment(MailAttachment $a): array
    {
        $message = $a->message()->with('locations.folder', 'account')->firstOrFail();
        $loc = $message->locations->first(fn ($l) => $l->uid !== null);
        if ($loc === null) {
            throw new MailError('server', 'This message is being moved. Try again in a minute.');
        }
        $account = $message->account;
        $session = $this->provider->connect($account->imapServer(), $this->sealer->open((string) $account->secret, $account->id));
        try {
            $session->open($loc->folder->path);
            $raw = $session->fetch([$loc->uid])[$loc->uid]['raw'] ?? null;
        } finally {
            $session->close();
        }
        if ($raw === null) {
            throw new MailError('server', 'This message is no longer on the mail server.');
        }
        foreach (Mime::parse($raw)['attachments'] as $part) {
            if ($part['part'] === $a->part) {
                return ['filename' => $a->filename, 'content_type' => $a->content_type, 'bytes' => $part['content']];
            }
        }
        throw new MailError('server', 'This attachment could not be read from the message.');
    }

    /** @return list<array{name: string, address: string}> people this mailbox has mail from or to */
    public function contacts(string $q): array
    {
        $like = '%'.self::like($q).'%';
        $rows = MailMessage::where('outbound', false)->where('automatic', false)
            ->where(fn ($w) => $w->whereLike('from_address', $like)->orWhereLike('from_name', $like))
            ->orderByDesc('received_at')->limit(50)->get(['from_name', 'from_address']);
        $out = [];
        foreach ($rows as $r) {
            $out[$r->from_address] ??= ['name' => $r->from_name, 'address' => $r->from_address];
        }

        return array_slice(array_values($out), 0, 10);
    }

    /** @return list<array{user_id: string, full_name: string}> */
    public function assignees(): array
    {
        return User::where('is_admin', true)->orderBy('name')->get(['id', 'name', 'email'])
            ->map(fn ($u) => ['user_id' => (string) $u->id, 'full_name' => $u->name ?: $u->email])->values()->all();
    }

    public static function iso(?DateTimeInterface $d): ?string
    {
        return $d === null ? null : CarbonImmutable::instance($d)->utc()->format('Y-m-d\TH:i:s\Z');
    }

    private static function truthy(mixed $v): bool
    {
        return in_array(is_string($v) ? strtolower($v) : $v, [true, 1, '1', 'true', 'yes', 'on'], true);
    }

    private static function like(string $s): string
    {
        $s = mb_substr(trim($s), 0, 100);

        // PostgreSQL's ILIKE escapes with a backslash; SQLite's LIKE (tests) has no escape character.
        return DB::getDriverName() === 'pgsql' ? str_replace(['\\', '%', '_'], ['\\\\', '\\%', '\\_'], $s) : $s;
    }

    private static function encodeCursor(MailThread $t): string
    {
        return rtrim(strtr(base64_encode(json_encode([self::iso($t->last_message_at), $t->id])), '+/', '-_'), '=');
    }

    /** @return array{0: string, 1: int}|null */
    private static function decodeCursor(?string $cursor): ?array
    {
        if ($cursor === null || $cursor === '' || strlen($cursor) > 200) {
            return null;
        }
        $v = json_decode((string) base64_decode(strtr($cursor, '-_', '+/')), true);
        if (! is_array($v) || count($v) !== 2 || ! is_string($v[0]) || ! is_int($v[1])) {
            return null;
        }
        try {
            return [CarbonImmutable::parse($v[0])->utc()->format('Y-m-d H:i:s'), $v[1]];
        } catch (\Throwable) {
            return null;
        }
    }
}
