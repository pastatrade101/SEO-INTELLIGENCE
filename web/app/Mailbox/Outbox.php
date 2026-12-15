<?php

namespace App\Mailbox;

use App\Mailbox\Provider\MailProvider;
use App\Models\MailAccount;
use App\Models\MailAction;
use App\Models\MailAttachment;
use App\Models\MailLocation;
use App\Models\MailMessage;
use App\Models\MailOutbox;
use App\Models\MailThread;
use App\Models\MailUpload;
use Carbon\CarbonImmutable;
use Illuminate\Database\UniqueConstraintViolationException;
use Illuminate\Http\File;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Storage;
use Illuminate\Support\Str;
use Illuminate\Validation\Rule;
use Symfony\Component\Mime\Address;
use Symfony\Component\Mime\Email;
use Symfony\Component\Mime\Header\MailboxListHeader;
use Throwable;

/**
 * Sending (mail module step 2): drafts and messages on their way out, in
 * mail_outbox.
 *
 *   draft    → being written (kept here and, as a copy, in the mailbox's Drafts)
 *   queued   → waiting: first the "Undo send" seconds, later the gap after a
 *              temporary refusal (1, 5, 20, 60 minutes)
 *   sending  → taken by one process under a ten-minute lease
 *   sent     → the outgoing server answered 250 to the whole message
 *   failed   → refused, or cut off after the hand-over: then it may or may not
 *              have gone, and it is never sent again without a person's yes
 *   cancelled
 *
 * The Message-ID is fixed when the row is made, so the copy in Sent and the
 * replies' threading always match what went out. The same idempotency key
 * (one per compose screen) always finds the same row, so a double click or a
 * retried request never sends twice. A sent message shows in its
 * conversation at once; the copy saved to Sent is matched by its Message-ID
 * when the mailbox is read, so it never shows twice.
 */
final class Outbox
{
    public const MODES = ['new', 'reply', 'reply_all', 'forward'];

    public const MAX_FILE = 15 * 1024 * 1024;

    public const MAX_TOTAL = 20 * 1024 * 1024;

    public const BLOCKED = ['exe', 'bat', 'cmd', 'com', 'scr', 'pif', 'msi', 'vbs', 'vbe', 'js', 'jse', 'wsf', 'wsh', 'ps1', 'jar', 'hta', 'cpl', 'reg', 'lnk'];

    public const MAYBE_SENT = 'The send was interrupted, so this message may or may not have been delivered. Check the Sent folder before sending it again.';

    private const RETRY_MINUTES = [1, 5, 20, 60];

    private const LEASE_MINUTES = 10;

    private const DISK = 'local';

    private const DIR = 'mail-uploads';

    public function __construct(private readonly MailProvider $provider, private readonly Sealer $sealer, private readonly Reader $reader) {}

    /** Validation for a message being written: the phone app's ComposeInput, snake_case. */
    public static function rules(): array
    {
        $id = 'regex:/^\d{1,18}$/';
        $rules = [
            'account_id' => ['required', $id],
            'idempotency_key' => ['required', 'string', 'min:8', 'max:100'],
            'mode' => ['nullable', Rule::in(self::MODES)],
            'reply_to_message_id' => ['nullable', $id],
            'subject' => ['nullable', 'string', 'max:500'],
            'body_text' => ['nullable', 'string', 'max:500000'],
            'upload_ids' => ['nullable', 'array', 'max:20'],
            'upload_ids.*' => [$id],
            'forward_attachment_ids' => ['nullable', 'array', 'max:40'],
            'forward_attachment_ids.*' => [$id],
            'draft_id' => ['nullable', $id],
        ];
        foreach (['to', 'cc', 'bcc'] as $k) {
            $rules[$k] = ['nullable', 'array', 'max:100'];
            $rules["{$k}.*"] = ['array'];
            $rules["{$k}.*.name"] = ['nullable', 'string', 'max:200'];
            $rules["{$k}.*.address"] = ['required', 'string', 'max:254', 'email:rfc'];
        }

        return $rules;
    }

    // ---------------------------------------------------------------- what people do

    /**
     * Queues a message. The same idempotency key answers the same row.
     *
     * @param  int  $delay  seconds to wait first ("Undo send")
     * @return array{0: MailOutbox, 1: bool} the row, and whether it was already there
     *
     * @throws OutboxRefused
     */
    public function queue(array $v, int $userId, int $delay = 0): array
    {
        $in = self::input($v);
        if ($in['to'] === [] && $in['cc'] === [] && $in['bcc'] === []) {
            throw new OutboxRefused(422, 'no_recipients', 'Add at least one recipient.', 'to');
        }
        if (trim($in['subject']) === '' && trim($in['body']) === '') {
            throw new OutboxRefused(422, 'empty_message', 'Write a subject or a message.', 'body_text');
        }
        $prior = MailOutbox::where('idempotency_key', $in['key'])->first();
        if ($prior !== null && $prior->status !== 'draft') {
            return [$prior, true];
        }

        try {
            return DB::transaction(function () use ($in, $userId, $delay, $prior) {
                [, $fields] = $this->prepare($in, $userId);
                $at = now()->addSeconds(max(0, $delay));
                $fields += ['status' => 'queued', 'send_after' => $at, 'next_attempt_at' => $at, 'attempts' => 0, 'error' => null, 'maybe_sent' => false, 'lease_until' => null];
                $draft = $in['draft_id'] !== null ? $this->ownDraft($in['draft_id'], $userId) : $prior;
                if ($draft !== null) {
                    if ($draft->status !== 'draft') {
                        return [$draft, true];
                    }
                    // The copy in Drafts goes now that it is being sent.
                    $draft->forceFill([...$fields, 'idempotency_key' => $in['key'], 'draft_dirty' => $draft->draft_key !== null])->save();

                    return [$draft, false];
                }
                $account = MailAccount::findOrFail($in['account_id']);

                return [MailOutbox::create([...$fields, 'user_id' => $userId, 'idempotency_key' => $in['key'], 'rfc_message_id' => self::newId($account)]), false];
            });
        } catch (UniqueConstraintViolationException) {
            // The same key at the same moment (a double click): the first one's row.
            return [MailOutbox::where('idempotency_key', $in['key'])->firstOrFail(), true];
        }
    }

    /** Saves a draft, or updates the one given by draft_id. @throws OutboxRefused */
    public function saveDraft(array $v, int $userId): MailOutbox
    {
        $in = self::input($v);

        return DB::transaction(function () use ($in, $userId) {
            [$account, $fields] = $this->prepare($in, $userId);
            if ($in['draft_id'] !== null) {
                $d = $this->ownDraft($in['draft_id'], $userId);
                if ($d === null) {
                    throw new OutboxRefused(404, 'not_found', 'This draft is no longer here.');
                }
                if ($d->status !== 'draft') {
                    throw new OutboxRefused(409, 'not_a_draft', 'This message has already been sent.');
                }
                $d->forceFill([...$fields, 'draft_dirty' => true])->save();

                return $d;
            }

            return MailOutbox::create([...$fields, 'user_id' => $userId, 'status' => 'draft', 'draft_dirty' => true,
                'idempotency_key' => 'draft-'.Str::uuid(), 'rfc_message_id' => self::newId($account)]);
        });
    }

    /** @throws OutboxRefused */
    public function discardDraft(MailOutbox $d): void
    {
        $n = MailOutbox::whereKey($d->id)->where('status', 'draft')->update(['status' => 'cancelled', 'draft_dirty' => $d->draft_key !== null]);
        if ($n === 0) {
            throw new OutboxRefused(409, 'not_a_draft', 'This message is no longer a draft.');
        }
    }

    /** "Undo send": back to a draft while it still waits. @throws OutboxRefused */
    public function undo(MailOutbox $o): MailOutbox
    {
        $n = MailOutbox::whereKey($o->id)->where('status', 'queued')->where('attempts', 0)
            ->update(['status' => 'draft', 'send_after' => null, 'next_attempt_at' => null, 'draft_dirty' => true]);
        if ($n === 0) {
            throw new OutboxRefused(409, 'too_late', 'Too late to undo: the message is already on its way.');
        }

        return $o->refresh();
    }

    /** Takes a waiting message out of the queue. @throws OutboxRefused */
    public function cancel(MailOutbox $o): void
    {
        $n = MailOutbox::whereKey($o->id)->where('status', 'queued')->update(['status' => 'cancelled', 'next_attempt_at' => null]);
        if ($n === 0) {
            throw new OutboxRefused(409, 'not_queued', 'Only a message still waiting to go can be cancelled.');
        }
    }

    /** Puts a failed message back in the queue; one that may have gone needs the person's yes. @throws OutboxRefused */
    public function retry(MailOutbox $o, bool $confirmMaybeSent = false): void
    {
        if ($o->status !== 'failed') {
            throw new OutboxRefused(409, 'not_failed', 'Only a message that failed can be sent again.');
        }
        if ($o->maybe_sent && ! $confirmMaybeSent) {
            throw new OutboxRefused(409, 'maybe_sent', 'This message may already have been delivered. Check the Sent folder or ask the recipient before sending it again.');
        }
        MailOutbox::whereKey($o->id)->where('status', 'failed')->update([
            'status' => 'queued', 'attempts' => 0, 'next_attempt_at' => now(), 'send_after' => now(), 'error' => null, 'maybe_sent' => false, 'lease_until' => null,
        ]);
    }

    /**
     * Keeps a file for a message being written. Programs and scripts are refused.
     *
     * @param  string  $source  the bytes, or a path to them when $isPath
     *
     * @throws OutboxRefused
     */
    public function upload(int $userId, string $filename, string $type, string $source, bool $isPath = false): MailUpload
    {
        $name = self::fileName($filename);
        $ext = strtolower((string) pathinfo($name, PATHINFO_EXTENSION));
        if (in_array($ext, self::BLOCKED, true)) {
            throw new OutboxRefused(422, 'blocked_file', "Programs and scripts (.{$ext}) cannot be sent. Put the file in a zip, or share it another way.", 'file');
        }
        $size = $isPath ? (int) @filesize($source) : strlen($source);
        if ($size <= 0) {
            throw new OutboxRefused(422, 'empty_file', 'This file is empty.', 'file');
        }
        if ($size > self::MAX_FILE) {
            throw new OutboxRefused(422, 'too_large', 'A file can be at most '.(self::MAX_FILE / 1048576).' MB.', 'file');
        }
        $type = strtolower(trim($type));
        $path = Str::random(40);
        $disk = Storage::disk(self::DISK);
        $ok = $isPath ? $disk->putFileAs(self::DIR, new File($source), $path) : $disk->put(self::DIR.'/'.$path, $source);
        if ($ok === false) {
            throw new OutboxRefused(500, 'not_saved', 'The file could not be saved. Try again.', 'file');
        }

        return MailUpload::create([
            'user_id' => $userId,
            'filename' => $name,
            'content_type' => preg_match('#^[a-z0-9][a-z0-9.+-]*/[a-z0-9][a-z0-9.+-]*$#', $type) === 1 ? mb_substr($type, 0, 150) : 'application/octet-stream',
            'size_bytes' => $size,
            'path' => $path,
        ]);
    }

    // ---------------------------------------------------------------- what people see

    /** The phone app's outbox item (MailOutboxItem). @param  array<int, MailUpload>  $uploads */
    public static function item(MailOutbox $o, array $uploads = []): array
    {
        return [
            'id' => (string) $o->id,
            'account_id' => (string) $o->mail_account_id,
            'account_address' => (string) $o->account?->email_address,
            'status' => $o->status,
            'mode' => $o->mode,
            'thread_id' => $o->mail_thread_id !== null ? (string) $o->mail_thread_id : null,
            'reply_to_message_id' => $o->reply_to_message_id !== null ? (string) $o->reply_to_message_id : null,
            'to_list' => array_values((array) $o->to_list),
            'cc_list' => array_values((array) $o->cc_list),
            'bcc_list' => array_values((array) $o->bcc_list),
            'subject' => $o->subject,
            'body_text' => $o->body_text,
            'uploads' => array_values(array_filter(array_map(fn ($id) => isset($uploads[$id]) ? [
                'id' => (string) $id, 'filename' => $uploads[$id]->filename, 'size_bytes' => $uploads[$id]->size_bytes, 'content_type' => $uploads[$id]->content_type,
            ] : null, (array) $o->upload_ids))),
            'forward_attachment_ids' => array_map('strval', (array) $o->forward_attachment_ids),
            'error' => $o->error,
            'maybe_sent' => (bool) $o->maybe_sent,
            'attempts' => $o->attempts,
            'send_after' => Reader::iso($o->send_after),
            'created_at' => Reader::iso($o->created_at),
            'updated_at' => Reader::iso($o->updated_at),
            'sent_at' => Reader::iso($o->sent_at),
        ];
    }

    /** The person's drafts and messages on their way, and what went out in the last two days. */
    public static function listFor(int $userId, int $limit = 100): array
    {
        $rows = MailOutbox::with('account:id,email_address')->where('user_id', $userId)
            ->where(fn ($q) => $q->whereIn('status', ['draft', 'queued', 'sending', 'failed'])
                ->orWhere(fn ($s) => $s->where('status', 'sent')->where('sent_at', '>', now()->subDays(2))))
            ->orderByDesc('updated_at')->orderByDesc('id')->limit($limit)->get();

        return self::items($rows);
    }

    /** @return array{draft: int, queued: int, sending: int, failed: int} */
    public static function counts(?int $userId): array
    {
        $out = ['draft' => 0, 'queued' => 0, 'sending' => 0, 'failed' => 0];
        if ($userId === null) {
            return $out;
        }
        foreach (MailOutbox::where('user_id', $userId)->whereIn('status', array_keys($out))->groupBy('status')->selectRaw('status, count(*) as n')->pluck('n', 'status') as $s => $n) {
            $out[$s] = (int) $n;
        }

        return $out;
    }

    /** What the person has on its way in one conversation (the phone's MailPending), and their drafts there. */
    public static function forThread(MailThread $t, ?int $userId): array
    {
        if ($userId === null) {
            return ['pending' => [], 'drafts' => []];
        }
        $rows = MailOutbox::with('account:id,email_address')->where('user_id', $userId)->where('mail_thread_id', $t->id)
            ->whereIn('status', ['draft', 'queued', 'sending', 'failed'])->orderBy('id')->get();

        return [
            'pending' => $rows->where('status', '!=', 'draft')->map(fn ($o) => [
                'id' => (string) $o->id, 'status' => $o->status, 'subject' => $o->subject, 'error' => $o->error,
                'maybe_sent' => (bool) $o->maybe_sent, 'send_after' => Reader::iso($o->send_after), 'created_at' => Reader::iso($o->created_at),
                'attempts' => (int) $o->attempts,
                'to' => array_values([...(array) $o->to_list, ...(array) $o->cc_list, ...(array) $o->bcc_list]),
            ])->values()->all(),
            'drafts' => self::items($rows->where('status', 'draft')),
        ];
    }

    /** @param  iterable<MailOutbox>  $rows */
    public static function items(iterable $rows): array
    {
        $rows = collect($rows);
        $ids = $rows->pluck('upload_ids')->flatten()->filter()->map(fn ($v) => (int) $v)->unique()->values()->all();
        $uploads = $ids === [] ? [] : MailUpload::whereIn('id', $ids)->get()->keyBy('id')->all();

        return $rows->map(fn ($o) => self::item($o, $uploads))->values()->all();
    }

    // ---------------------------------------------------------------- the sending loop

    /**
     * Sends what is due and keeps the mailbox's Sent and Drafts copies in step.
     * Run every couple of seconds by mail:idle, and every minute by mail:sync.
     *
     * @return array{sent: int, retrying: int, failed: int}
     */
    public function deliverDue(int $limit = 10): array
    {
        $r = ['sent' => 0, 'retrying' => 0, 'failed' => 0];
        if (! self::due()) {
            return $r;
        }
        $r['failed'] += $this->failInterrupted();
        if (config('mailbox.send')) {
            for ($i = 0; $i < $limit; $i++) {
                $row = $this->claim();
                if ($row === null) {
                    break;
                }
                $r[$this->sendOne($row)]++;
            }
        }
        $this->copies();
        $this->drafts();

        return $r;
    }

    /** One cheap question each round: is anything waiting? */
    public static function due(): bool
    {
        $now = now();

        return MailOutbox::where(fn ($q) => $q
            ->where(fn ($w) => $w->where('status', 'queued')->where('next_attempt_at', '<=', $now))
            ->orWhere(fn ($w) => $w->where('status', 'sending')->where('lease_until', '<', $now))
            ->orWhere(fn ($w) => $w->where('draft_dirty', true)->where(fn ($x) => $x->whereNull('draft_retry_at')->orWhere('draft_retry_at', '<=', $now)))
            ->orWhere(fn ($w) => $w->where('copy_state', 'pending')->where('next_attempt_at', '<=', $now)))->exists();
    }

    /** Sends one message now, whatever its wait (tests and the demo). */
    public function sendNow(MailOutbox $o): string
    {
        MailOutbox::whereKey($o->id)->where('status', 'queued')->update(['next_attempt_at' => now()->subSecond()]);
        $row = $this->claim();

        return $row === null ? 'none' : $this->sendOne($row);
    }

    /** A lease that ran out mid-send: the outcome is unknown, so it fails and waits for a person. */
    public function failInterrupted(): int
    {
        return MailOutbox::where('status', 'sending')->where('lease_until', '<', now())
            ->update(['status' => 'failed', 'lease_until' => null, 'maybe_sent' => true, 'error' => self::MAYBE_SENT]);
    }

    /** Files older than two days that no draft or waiting message uses, and old outbox rows. */
    public function clean(bool $force = false): void
    {
        if (! $force && ! Cache::add('mail.outbox.clean', 1, 3600)) {
            return;
        }
        $keep = MailOutbox::whereIn('status', ['draft', 'queued', 'sending', 'failed'])
            ->orWhere(fn ($q) => $q->where('status', 'sent')->where('copy_state', 'pending'))
            ->pluck('upload_ids')->flatten()->filter()->map(fn ($v) => (int) $v)->unique()->values()->all();
        foreach (MailUpload::where('created_at', '<', now()->subDays(2))->whereNotIn('id', $keep)->limit(500)->get() as $u) {
            Storage::disk(self::DISK)->delete(self::DIR.'/'.$u->path);
            $u->delete();
        }
        MailOutbox::where('status', 'cancelled')->where('draft_dirty', false)->where('updated_at', '<', now()->subDays(7))->delete();
        MailOutbox::whereIn('status', ['sent', 'failed'])->where('draft_dirty', false)->where('updated_at', '<', now()->subDays(30))->delete();
    }

    private function claim(): ?MailOutbox
    {
        for ($try = 0; $try < 3; $try++) {
            $id = MailOutbox::where('status', 'queued')->where('next_attempt_at', '<=', now())->orderBy('next_attempt_at')->orderBy('id')->value('id');
            if ($id === null) {
                return null;
            }
            $won = MailOutbox::whereKey($id)->where('status', 'queued')->update([
                'status' => 'sending', 'attempts' => DB::raw('attempts + 1'), 'lease_until' => now()->addMinutes(self::LEASE_MINUTES),
            ]);
            if ($won === 1) {
                return MailOutbox::find($id);
            }
        }

        return null;
    }

    /** @return 'sent'|'retrying'|'failed' */
    private function sendOne(MailOutbox $row): string
    {
        $stage = 'prepare';
        try {
            $account = MailAccount::with('folders')->find($row->mail_account_id);
            if ($account === null || ! $account->canSend()) {
                throw new SendError('This mailbox cannot send: add its outgoing server in Mailboxes, or turn the mailbox back on.');
            }
            $password = $this->sealer->open((string) $account->secret, $account->id);
            $files = $this->files($row, true);
            $date = CarbonImmutable::now();
            $raw = self::build($row, $account, $files, $date);
            $stage = 'smtp';
            $answer = $this->provider->send($account->smtpServer(), $password, $account->email_address, self::recipients($row), $raw);
            $stage = 'after';
            $sentFolder = $account->folder('sent');
            $row->forceFill([
                'status' => 'sent', 'sent_at' => $date, 'smtp_response' => mb_substr($answer, 0, 500), 'lease_until' => null,
                'error' => null, 'maybe_sent' => false, 'copy_state' => $sentFolder !== null ? 'pending' : 'none', 'next_attempt_at' => now(),
            ])->save();
            try {
                $this->recordSent($row, $account, $files, $date, strlen($raw));
            } catch (Throwable $e) {
                Log::error('mail: a sent message could not be shown in its conversation', ['outbox' => $row->id, 'error' => $e::class.': '.mb_substr($e->getMessage(), 0, 300)]);
            }
            if ($sentFolder !== null) {
                $this->saveCopy($row, $account, $password, self::withBcc($raw, $row));
            }

            return 'sent';
        } catch (SendError $e) {
            return $this->sendFailed($row, $e->getMessage(), $e->temporary, $e->maybeSent);
        } catch (MailError $e) {
            return $this->sendFailed($row, $e->getMessage(), $e->kind === 'server', false);
        } catch (SealException $e) {
            return $this->sendFailed($row, $e->getMessage(), false, false);
        } catch (Throwable $e) {
            Log::error('mail: sending failed unexpectedly', ['outbox' => $row->id, 'stage' => $stage, 'error' => $e::class.': '.mb_substr($e->getMessage(), 0, 300)]);
            if ($stage === 'after') {
                return 'sent';
            }

            return $stage === 'smtp'
                ? $this->sendFailed($row, 'Sending stopped unexpectedly, so this message may or may not have been delivered. Check the Sent folder before sending it again.', false, true)
                : $this->sendFailed($row, 'This message could not be prepared for sending. Open it, check it and send it again.', false, false);
        }
    }

    private function sendFailed(MailOutbox $row, string $message, bool $temporary, bool $maybeSent): string
    {
        $gap = self::RETRY_MINUTES[$row->attempts - 1] ?? null;
        if ($temporary && ! $maybeSent && $gap !== null) {
            $row->forceFill(['status' => 'queued', 'lease_until' => null, 'error' => mb_substr($message, 0, 500), 'next_attempt_at' => now()->addMinutes($gap)])->save();

            return 'retrying';
        }
        $row->forceFill(['status' => 'failed', 'lease_until' => null, 'error' => mb_substr($message, 0, 500), 'maybe_sent' => $maybeSent])->save();
        Log::warning('mail: a message was not sent', ['outbox' => $row->id, 'maybe_sent' => $maybeSent]);

        return 'failed';
    }

    /**
     * The sent message in its conversation at once (the mailbox's own copy is
     * matched to it by Message-ID when Sent is read), and the answered message
     * flagged here and on the server.
     *
     * @param  list<array{filename: string, content_type: string, bytes: string}>  $files
     */
    private function recordSent(MailOutbox $row, MailAccount $account, array $files, CarbonImmutable $date, int $size): void
    {
        DB::transaction(function () use ($row, $account, $files, $date, $size) {
            $refs = array_values(array_unique(array_filter([...explode(' ', (string) $row->references), ...($row->in_reply_to ? [$row->in_reply_to] : [])])));
            $message = MailMessage::where('mail_account_id', $account->id)->where('message_key', $row->rfc_message_id)->first();
            if ($message === null) {
                $sentFolder = $account->folder('sent');
                $thread = Threads::place($account, $row->rfc_message_id, $refs);
                $message = MailMessage::create([
                    'mail_account_id' => $account->id,
                    'mail_thread_id' => $thread->id,
                    'message_key' => $row->rfc_message_id,
                    'in_reply_to' => $row->in_reply_to,
                    'from_name' => $account->display_name,
                    'from_address' => strtolower($account->email_address),
                    'to_list' => (array) $row->to_list,
                    'cc_list' => (array) $row->cc_list,
                    'bcc_list' => (array) $row->bcc_list,
                    'reply_to_list' => [],
                    'subject' => $row->subject,
                    'snippet' => Mime::snippet($row->body_text),
                    'sent_at' => $date,
                    'received_at' => $date,
                    'body_text' => mb_substr($row->body_text, 0, Mime::MAX_TEXT),
                    'body_html' => null,
                    'remote_images' => 0,
                    'outbound' => true,
                    'automatic' => false,
                    'monitor_test' => false,
                    'has_attachments' => $files !== [],
                    'size_bytes' => $size,
                    'seen' => true, 'flagged' => false, 'answered' => false, 'draft' => false,
                    // Kept while the copy in Sent is saved and read back (or for a day, with no Sent folder).
                    'pending_until' => $sentFolder !== null ? now()->addMinutes(15) : now()->addDay(),
                ]);
                foreach ($refs as $ref) {
                    DB::table('mail_refs')->insert(['mail_account_id' => $account->id, 'mail_message_id' => $message->id, 'ref_key' => $ref]);
                }
                foreach (array_values($files) as $i => $f) {
                    MailAttachment::create(['mail_message_id' => $message->id, 'part' => $i, 'filename' => $f['filename'],
                        'content_type' => $f['content_type'], 'size_bytes' => strlen($f['bytes']), 'inline' => false]);
                }
                if ($sentFolder !== null) {
                    MailLocation::create(['mail_message_id' => $message->id, 'mail_folder_id' => $sentFolder->id, 'uid' => null]);
                }
            }
            $row->forceFill(['mail_message_id' => $message->id, 'mail_thread_id' => $message->mail_thread_id])->save();
            Threads::refresh([$message->mail_thread_id]);

            if ($row->reply_to_message_id !== null && $row->mode !== 'forward') {
                $parent = MailMessage::with('locations')->find($row->reply_to_message_id);
                if ($parent !== null && ! $parent->answered) {
                    foreach ($parent->locations->whereNotNull('uid') as $loc) {
                        MailAction::create(['mail_account_id' => $parent->mail_account_id, 'mail_folder_id' => $loc->mail_folder_id,
                            'mail_message_id' => $parent->id, 'uid' => $loc->uid, 'action' => 'answered']);
                    }
                    $parent->forceFill(['answered' => true, 'pending_until' => now()->addMinutes(10)])->save();
                }
            }
        });
    }

    /** Saves the copy in Sent, unless the mail server already kept one (found by Message-ID). */
    private function saveCopy(MailOutbox $row, MailAccount $account, string $password, string $raw): void
    {
        $folder = $account->folder('sent');
        if ($folder === null) {
            $row->forceFill(['copy_state' => 'none'])->save();

            return;
        }
        $session = null;
        try {
            $session = $this->provider->connect($account->imapServer(), $password);
            $session->open($folder->path, true);
            $state = 'server';
            if ($session->findMessageId($row->rfc_message_id) === []) {
                $session->append($folder->path, $raw, ['\\Seen']);
                $state = 'saved';
            }
            $row->forceFill(['copy_state' => $state, 'saved_to_sent' => true])->save();
            // Read Sent soon, so the portal's message gets the server's copy.
            MailAccount::whereKey($account->id)->where('status', 'connected')->update(['next_sync_at' => now()]);
        } catch (Throwable $e) {
            $n = $row->copy_attempts + 1;
            $gap = self::RETRY_MINUTES[$n - 1] ?? null;
            $row->forceFill(['copy_attempts' => $n, 'copy_state' => $gap !== null ? 'pending' : 'failed', 'next_attempt_at' => $gap !== null ? now()->addMinutes($gap) : null])->save();
            Log::warning('mail: the copy in Sent was not saved', ['outbox' => $row->id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
        } finally {
            $session?->close();
        }
    }

    /** Copies in Sent that did not save the first time. */
    private function copies(): void
    {
        MailOutbox::where('copy_state', 'pending')->where('sent_at', '<=', now()->subDay())->update(['copy_state' => 'failed']);
        $rows = MailOutbox::where('copy_state', 'pending')->where('status', 'sent')->where('next_attempt_at', '<=', now())->orderBy('id')->limit(5)->get();
        foreach ($rows as $row) {
            $account = MailAccount::with('folders')->find($row->mail_account_id);
            try {
                if ($account === null || $account->secret === null) {
                    throw new SendError('The mailbox is gone.');
                }
                $password = $this->sealer->open((string) $account->secret, $account->id);
                $raw = self::withBcc(self::build($row, $account, $this->files($row, true), CarbonImmutable::instance($row->sent_at ?? now())), $row);
            } catch (Throwable $e) {
                $n = $row->copy_attempts + 1;
                $gap = self::RETRY_MINUTES[$n - 1] ?? null;
                $row->forceFill(['copy_attempts' => $n, 'copy_state' => $gap !== null ? 'pending' : 'failed', 'next_attempt_at' => $gap !== null ? now()->addMinutes($gap) : null])->save();

                continue;
            }
            $this->saveCopy($row, $account, $password, $raw);
        }
    }

    /** Drafts' copies in the mailbox's Drafts folder: the new version saved, the old one (or a sent draft's) removed. */
    private function drafts(): void
    {
        $rows = MailOutbox::where('draft_dirty', true)
            ->where(fn ($q) => $q->whereNull('draft_retry_at')->orWhere('draft_retry_at', '<=', now()))
            ->orderBy('id')->limit(10)->get();
        foreach ($rows->groupBy('mail_account_id') as $accountId => $group) {
            $account = MailAccount::with('folders')->find($accountId);
            $folder = $account?->folder('drafts');
            if ($account === null || $folder === null || $account->secret === null || $account->status === 'paused') {
                DB::table('mail_outbox')->whereIn('id', $group->pluck('id'))->update(['draft_dirty' => false]);

                continue;
            }
            $session = null;
            try {
                $session = $this->provider->connect($account->imapServer(), $this->sealer->open((string) $account->secret, $account->id));
                $session->open($folder->path, true);
                foreach ($group as $row) {
                    $stamp = $row->getRawOriginal('updated_at');
                    $old = $row->draft_key;
                    $new = null;
                    if ($row->status === 'draft') {
                        $new = self::newId($account, 'draft');
                        $session->append($folder->path, self::withBcc(self::build($row, $account, $this->files($row, false), CarbonImmutable::now(), $new), $row), ['\\Draft', '\\Seen']);
                    }
                    if ($old !== null) {
                        $session->expunge($session->findMessageId($old));
                        self::forgetDraftCopy($account, $old);
                    }
                    DB::table('mail_outbox')->where('id', $row->id)->update(['draft_key' => $new, 'draft_retry_at' => null]);
                    // Saved again meanwhile: leave it marked, so the newest version goes up next round.
                    DB::table('mail_outbox')->where('id', $row->id)->where('updated_at', $stamp)->update(['draft_dirty' => false]);
                }
            } catch (Throwable $e) {
                DB::table('mail_outbox')->whereIn('id', $group->pluck('id'))->update(['draft_retry_at' => now()->addMinutes(2)]);
                Log::warning('mail: a draft could not be saved in the mailbox', ['account' => $account->id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
            } finally {
                $session?->close();
            }
        }
    }

    /** The portal's own record of a draft copy that is gone from the server. */
    private static function forgetDraftCopy(MailAccount $account, string $key): void
    {
        $messages = MailMessage::where('mail_account_id', $account->id)->where('message_key', $key)->get(['id', 'mail_thread_id']);
        if ($messages->isEmpty()) {
            return;
        }
        MailLocation::whereIn('mail_message_id', $messages->pluck('id'))->delete();
        MailMessage::whereIn('id', $messages->pluck('id'))->delete();
        Threads::refresh($messages->pluck('mail_thread_id')->all());
    }

    // ---------------------------------------------------------------- building the message

    /**
     * The message as it goes out (Bcc never in the headers).
     *
     * @param  list<array{filename: string, content_type: string, bytes: string}>  $files
     */
    public static function build(MailOutbox $row, MailAccount $account, array $files, CarbonImmutable $date, ?string $messageId = null): string
    {
        $email = new Email;
        $email->from(new Address($account->email_address, self::headerText($account->display_name)));
        foreach (['to', 'cc', 'bcc'] as $k) {
            $list = array_map(fn ($a) => new Address($a['address'], self::headerText($a['name'] ?? '')), (array) $row->{$k.'_list'});
            if ($list !== []) {
                $email->{$k}(...$list);
            }
        }
        $email->subject(self::headerText($row->subject));
        $email->date($date);
        $email->text($row->body_text);
        $email->html(self::html($row->body_text));
        $h = $email->getHeaders();
        $h->addIdHeader('Message-ID', $messageId ?? $row->rfc_message_id);
        if ($row->in_reply_to) {
            $h->addIdHeader('In-Reply-To', $row->in_reply_to);
        }
        $refs = array_values(array_filter(explode(' ', (string) $row->references)));
        if ($refs !== []) {
            $h->addIdHeader('References', $refs);
        }
        $h->addTextHeader('X-Mailer', 'Pastatrade101 portal');
        foreach ($files as $f) {
            $email->attach($f['bytes'], $f['filename'], $f['content_type']);
        }

        return $email->toString();
    }

    /** The sender's own copy keeps the Bcc line. */
    public static function withBcc(string $raw, MailOutbox $row): string
    {
        $bcc = array_map(fn ($a) => new Address($a['address'], self::headerText($a['name'] ?? '')), (array) $row->bcc_list);

        return $bcc === [] ? $raw : (new MailboxListHeader('Bcc', $bcc))->toString()."\r\n".$raw;
    }

    /** Plain text as simple HTML (the other half of the message). */
    public static function html(string $text): string
    {
        $out = [];
        $quote = [];
        $flush = function () use (&$out, &$quote) {
            if ($quote !== []) {
                $out[] = '<blockquote style="margin:0 0 0 .8ex;padding-left:1ex;border-left:1px solid #ccc;color:#555">'.implode('<br>', $quote).'</blockquote>';
                $quote = [];
            }
        };
        foreach (explode("\n", str_replace("\r", '', $text)) as $line) {
            if (str_starts_with($line, '>')) {
                $quote[] = htmlspecialchars(ltrim(substr($line, 1), ' '), ENT_QUOTES | ENT_HTML5, 'UTF-8');

                continue;
            }
            $flush();
            $out[] = htmlspecialchars($line, ENT_QUOTES | ENT_HTML5, 'UTF-8').'<br>';
        }
        $flush();

        return '<div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:1.5;color:#1f2328">'.implode("\n", $out).'</div>';
    }

    /** @return list<string> every address the message goes to */
    private static function recipients(MailOutbox $row): array
    {
        $all = [];
        foreach ([...(array) $row->to_list, ...(array) $row->cc_list, ...(array) $row->bcc_list] as $a) {
            $all[strtolower($a['address'])] = true;
        }

        return array_keys($all);
    }

    /** @return list<array{filename: string, content_type: string, bytes: string}> */
    private function files(MailOutbox $row, bool $withForwarded): array
    {
        $out = [];
        $ids = array_map('intval', (array) $row->upload_ids);
        if ($ids !== []) {
            $uploads = MailUpload::whereIn('id', $ids)->get()->keyBy('id');
            foreach ($ids as $id) {
                $u = $uploads->get($id);
                $bytes = $u !== null ? Storage::disk(self::DISK)->get(self::DIR.'/'.$u->path) : null;
                if ($bytes === null) {
                    throw new SendError('An attached file is no longer here. Attach it again and send.');
                }
                $out[] = ['filename' => $u->filename, 'content_type' => $u->content_type, 'bytes' => $bytes];
            }
        }
        $fwd = array_map('intval', (array) $row->forward_attachment_ids);
        if ($withForwarded && $fwd !== []) {
            $atts = MailAttachment::whereIn('id', $fwd)->get()->keyBy('id');
            foreach ($fwd as $id) {
                $a = $atts->get($id);
                if ($a === null) {
                    throw new SendError('A forwarded file is no longer in the mailbox. Forward the message again.');
                }
                try {
                    $f = $this->reader->attachment($a);
                } catch (MailError|SealException $e) {
                    throw new SendError("The forwarded file {$a->filename} could not be read from the mailbox: ".$e->getMessage(), temporary: true);
                }
                $out[] = ['filename' => $a->filename, 'content_type' => $a->content_type, 'bytes' => $f['bytes']];
            }
        }

        return $out;
    }

    // ---------------------------------------------------------------- checking what was asked

    /** @return array{0: MailAccount, 1: array<string, mixed>} the mailbox and the row's fields */
    private function prepare(array $in, int $userId): array
    {
        $account = MailAccount::find($in['account_id']);
        if ($account === null) {
            throw new OutboxRefused(404, 'not_found', 'This mailbox is no longer here.', 'account_id');
        }
        if (! $account->canSend()) {
            throw new OutboxRefused(403, 'cannot_send', 'This mailbox cannot send yet: add its outgoing (SMTP) server in Mailboxes.', 'account_id');
        }
        $parent = null;
        if ($in['reply_to'] !== null) {
            $parent = MailMessage::where('id', $in['reply_to'])->where('mail_account_id', $account->id)->first();
            if ($parent === null) {
                throw new OutboxRefused(404, 'not_found', 'The message being answered is not in this mailbox.', 'reply_to_message_id');
            }
        }
        if ($in['mode'] !== 'new' && $parent === null) {
            throw new OutboxRefused(422, 'reply_to_required', 'Say which message this answers or forwards.', 'reply_to_message_id');
        }
        $forwardBytes = 0;
        if ($in['forwards'] !== []) {
            $atts = $parent !== null ? MailAttachment::whereIn('id', $in['forwards'])->where('mail_message_id', $parent->id)->get(['id', 'size_bytes']) : collect();
            if ($atts->count() !== count($in['forwards'])) {
                throw new OutboxRefused(422, 'attachment_not_found', 'A forwarded file does not belong to the forwarded message.', 'forward_attachment_ids');
            }
            $forwardBytes = (int) $atts->sum('size_bytes');
        }
        $uploadBytes = 0;
        if ($in['uploads'] !== []) {
            $ups = MailUpload::whereIn('id', $in['uploads'])->where('user_id', $userId)->get(['id', 'size_bytes']);
            if ($ups->count() !== count($in['uploads'])) {
                throw new OutboxRefused(422, 'upload_not_found', 'An attached file was not found. Attach it again.', 'upload_ids');
            }
            $uploadBytes = (int) $ups->sum('size_bytes');
        }
        if ($uploadBytes + $forwardBytes > self::MAX_TOTAL) {
            throw new OutboxRefused(422, 'too_large', 'The attachments come to more than '.(self::MAX_TOTAL / 1048576).' MB. Send fewer or smaller files.', 'upload_ids');
        }

        return [$account, [
            'mail_account_id' => $account->id,
            'mode' => $in['mode'],
            'mail_thread_id' => $parent?->mail_thread_id,
            'reply_to_message_id' => $parent?->id,
            'in_reply_to' => $parent !== null && $in['mode'] !== 'forward' && self::validId($parent->message_key) ? $parent->message_key : null,
            'references' => $parent !== null ? (implode(' ', self::references($parent)) ?: null) : null,
            'to_list' => $in['to'],
            'cc_list' => $in['cc'],
            'bcc_list' => $in['bcc'],
            'subject' => $in['subject'],
            'body_text' => $in['body'],
            'upload_ids' => $in['uploads'],
            'forward_attachment_ids' => $in['forwards'],
        ]];
    }

    private function ownDraft(int $id, int $userId): ?MailOutbox
    {
        return MailOutbox::whereKey($id)->where('user_id', $userId)->lockForUpdate()->first();
    }

    /** The parent's chain and the parent, at most 20, keeping the first (the conversation's root). @return list<string> */
    private static function references(MailMessage $parent): array
    {
        $refs = DB::table('mail_refs')->where('mail_message_id', $parent->id)->orderBy('id')->pluck('ref_key')->all();
        $refs[] = $parent->message_key;
        $refs = array_values(array_unique(array_filter($refs, fn ($r) => self::validId((string) $r))));
        if (count($refs) > 20) {
            $refs = [$refs[0], ...array_slice($refs, -19)];
        }

        return $refs;
    }

    private static function validId(string $id): bool
    {
        if ($id === '' || str_starts_with($id, 'hash:') || strlen($id) > 250 || preg_match('/[\s<>"]/', $id) === 1) {
            return false;
        }
        try {
            new Address($id);

            return true;
        } catch (Throwable) {
            return false;
        }
    }

    /** @return array<string, mixed> */
    private static function input(array $v): array
    {
        $list = function (string $k) use ($v): array {
            $out = [];
            foreach ((array) ($v[$k] ?? []) as $a) {
                $address = strtolower(trim((string) ($a['address'] ?? '')));
                try {
                    new Address($address);
                } catch (Throwable) {
                    throw new OutboxRefused(422, 'bad_address', "\"{$address}\" is not an email address.", $k);
                }
                $out[$address] ??= ['name' => self::headerText(mb_substr((string) ($a['name'] ?? ''), 0, 200)), 'address' => $address];
            }

            return array_values($out);
        };
        $ids = fn (string $k) => array_values(array_unique(array_map('intval', (array) ($v[$k] ?? []))));

        return [
            'account_id' => (int) $v['account_id'],
            'key' => trim((string) $v['idempotency_key']),
            'mode' => in_array($v['mode'] ?? null, self::MODES, true) ? $v['mode'] : 'new',
            'reply_to' => filled($v['reply_to_message_id'] ?? null) ? (int) $v['reply_to_message_id'] : null,
            'to' => $list('to'),
            'cc' => $list('cc'),
            'bcc' => $list('bcc'),
            'subject' => mb_substr(self::headerText((string) ($v['subject'] ?? '')), 0, 500),
            'body' => str_replace(["\r\n", "\r"], "\n", (string) ($v['body_text'] ?? '')),
            'uploads' => $ids('upload_ids'),
            'forwards' => $ids('forward_attachment_ids'),
            'draft_id' => filled($v['draft_id'] ?? null) ? (int) $v['draft_id'] : null,
        ];
    }

    /** One line, no control characters (no header injection). */
    private static function headerText(string $s): string
    {
        return trim((string) preg_replace('/[\x00-\x1F\x7F]+/u', ' ', $s));
    }

    private static function fileName(string $name): string
    {
        $name = str_replace('\\', '/', $name);
        $name = basename($name);
        $name = (string) preg_replace('/[\x00-\x1F\x7F"]+/u', '', $name);
        $name = rtrim(trim($name), '. ');

        return $name !== '' ? mb_substr($name, -200) : 'file';
    }

    private static function newId(MailAccount $account, string $kind = 'portal'): string
    {
        $domain = strtolower((string) substr(strrchr($account->email_address, '@') ?: '@localhost', 1));

        return $kind.'.'.Str::lower((string) Str::ulid()).'@'.$domain;
    }
}
