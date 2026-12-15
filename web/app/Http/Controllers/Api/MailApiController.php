<?php

namespace App\Http\Controllers\Api;

use App\Http\Api\Envelope;
use App\Http\Controllers\Admin\MailController;
use App\Http\Controllers\Controller;
use App\Mailbox\ActionRefused;
use App\Mailbox\Actions;
use App\Mailbox\MailError;
use App\Mailbox\Outbox;
use App\Mailbox\OutboxRefused;
use App\Mailbox\Reader;
use App\Mailbox\SealException;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use App\Models\MailAttachment;
use App\Models\MailFolder;
use App\Models\MailOutbox;
use App\Models\MailThread;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Symfony\Component\HttpFoundation\Response;

/**
 * /api/mail/* for the Makutano Sites phone app, field for field as the app
 * reads them (docs/mail-module.md): read, search, mark, file and download,
 * and write, reply, forward, drafts and the outbox. "Queued" is not "sent":
 * the app watches the outbox until a message says sent.
 */
class MailApiController extends Controller
{
    public function overview(Request $request, Reader $reader): JsonResponse
    {
        return Envelope::ok($reader->overview((int) $request->user()->id));
    }

    public function sync(string $account, Syncer $syncer): JsonResponse
    {
        $a = MailAccount::findOrFail(self::id($account));
        if ($a->status === 'paused' || $a->secret === null || ! Syncer::enabled()) {
            return Envelope::ok(['syncing' => false]);
        }
        // A mailbox read before is quick to check again: do it now, so pull-to-refresh shows new mail.
        if ($a->status === 'connected' && $a->last_synced_at !== null) {
            $syncer->sync($a);

            return Envelope::ok(['syncing' => false]);
        }
        $a->forceFill(['next_sync_at' => now()])->save();

        return Envelope::ok(['syncing' => true]);
    }

    public function threads(Request $request, Reader $reader): JsonResponse
    {
        $v = $request->validate([
            'box' => ['nullable', Rule::in(Reader::BOXES)],
            'account_id' => ['nullable', 'regex:/^\d{1,18}$/'],
            'folder_id' => ['nullable', 'regex:/^\d{1,18}$/'],
            'q' => ['nullable', 'string', 'max:200'],
            'from' => ['nullable', 'string', 'max:200'],
            'subject' => ['nullable', 'string', 'max:200'],
            'unread' => ['nullable', 'string', 'max:5'],
            'flagged' => ['nullable', 'string', 'max:5'],
            'has_attachments' => ['nullable', 'string', 'max:5'],
            'status' => ['nullable', Rule::in(['open', 'pending', 'closed'])],
            'cursor' => ['nullable', 'string', 'max:200'],
            'limit' => ['nullable', 'integer', 'min:1', 'max:100'],
        ]);

        return Envelope::ok($reader->threads($v));
    }

    public function thread(Request $request, string $thread, Reader $reader): JsonResponse
    {
        $images = $request->query('images');

        return Envelope::ok($reader->thread(MailThread::findOrFail(self::id($thread)), is_string($images) ? mb_substr($images, 0, 500) : null, (int) $request->user()->id));
    }

    public function updateThread(Request $request, string $thread): JsonResponse
    {
        $t = MailThread::with('account')->findOrFail(self::id($thread));
        $v = $request->validate([
            'status' => ['nullable', Rule::in(['open', 'pending', 'closed'])],
            'assigned_user_id' => ['nullable'],
        ]);
        if (isset($v['status'])) {
            $t->forceFill(['status' => $v['status']])->save();
        }

        return Envelope::ok(Reader::threadRow($t));
    }

    public function actions(Request $request): JsonResponse
    {
        $v = $request->validate([
            'action' => ['required', Rule::in(Actions::ACTIONS)],
            'thread_ids' => ['nullable', 'array', 'max:200'],
            'thread_ids.*' => ['regex:/^\d{1,18}$/'],
            'message_ids' => ['nullable', 'array', 'max:500'],
            'message_ids.*' => ['regex:/^\d{1,18}$/'],
            'target_folder_id' => ['nullable', 'regex:/^\d{1,18}$/'],
            'from_folder_id' => ['nullable', 'regex:/^\d{1,18}$/'],
        ]);
        $target = isset($v['target_folder_id']) ? MailFolder::find((int) $v['target_folder_id']) : null;
        if ($v['action'] === 'move' && $target === null) {
            return Envelope::error(422, 'no_folder', 'Choose a folder to move to.', 'target_folder_id');
        }
        try {
            $changed = Actions::apply(MailController::messages($v), $v['action'], $target);
        } catch (ActionRefused $e) {
            return Envelope::error(422, $e->reason, $e->getMessage());
        }

        return Envelope::ok(['changed' => $changed]);
    }

    public function attachment(string $attachment, Reader $reader): Response
    {
        try {
            $file = $reader->attachment(MailAttachment::findOrFail(self::id($attachment)));
        } catch (MailError|SealException $e) {
            return Envelope::error(409, 'mail_server', $e->getMessage());
        }

        return MailController::download($file);
    }

    public function contacts(Request $request, Reader $reader): JsonResponse
    {
        $q = trim((string) $request->query('q', ''));

        return Envelope::ok(['contacts' => mb_strlen($q) < 2 ? [] : $reader->contacts($q)]);
    }

    /** The raw file is the body; ?filename=&type= name it. */
    public function upload(Request $request, Outbox $outbox): JsonResponse
    {
        $name = (string) $request->query('filename', '');
        $type = (string) $request->query('type', 'application/octet-stream');
        $bytes = $request->getContent();
        if ($name === '' || mb_strlen($name) > 255) {
            return Envelope::error(422, 'validation', 'Give the file a name (?filename=).', 'filename');
        }

        return self::guard(function () use ($request, $outbox, $name, $type, $bytes) {
            $u = $outbox->upload((int) $request->user()->id, $name, $type, $bytes);

            return Envelope::ok(['id' => (string) $u->id, 'filename' => $u->filename, 'size_bytes' => $u->size_bytes, 'content_type' => $u->content_type], 'Uploaded', 201);
        });
    }

    /** 202 when queued, 200 for the same idempotency key again. The phone sends at once (no undo wait). */
    public function send(Request $request, Outbox $outbox): JsonResponse
    {
        $v = $request->validate(Outbox::rules());

        return self::guard(function () use ($v, $request, $outbox) {
            [$row, $replay] = $outbox->queue($v, (int) $request->user()->id, 0);

            return Envelope::ok(['id' => (string) $row->id, 'status' => $row->status], $replay ? 'Already queued' : 'Queued', $replay ? 200 : 202);
        });
    }

    public function saveDraft(Request $request, Outbox $outbox): JsonResponse
    {
        $v = $request->validate(Outbox::rules());

        return self::guard(fn () => Envelope::ok(['id' => (string) $outbox->saveDraft($v, (int) $request->user()->id)->id]));
    }

    public function discardDraft(Request $request, string $id, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $id, $outbox) {
            $outbox->discardDraft(self::own($request, $id));

            return Envelope::ok(null, 'Discarded');
        });
    }

    public function outbox(Request $request): JsonResponse
    {
        return Envelope::ok(['items' => Outbox::listFor((int) $request->user()->id)]);
    }

    public function retry(Request $request, string $id, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $id, $outbox) {
            $outbox->retry(self::own($request, $id), $request->boolean('confirm_maybe_sent'));

            return Envelope::ok(['id' => $id, 'status' => 'queued']);
        });
    }

    public function cancel(Request $request, string $id, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $id, $outbox) {
            $outbox->cancel(self::own($request, $id));

            return Envelope::ok(['id' => $id, 'status' => 'cancelled']);
        });
    }

    public function assignees(Reader $reader): JsonResponse
    {
        return Envelope::ok(['people' => $reader->assignees()]);
    }

    public function templates(): JsonResponse
    {
        return Envelope::ok(['templates' => []]);
    }

    public function renderTemplate(): JsonResponse
    {
        return Envelope::error(404, 'not_found', 'This site has no mail templates.');
    }

    private static function own(Request $request, string $id): MailOutbox
    {
        return MailOutbox::where('user_id', $request->user()->id)->findOrFail(self::id($id));
    }

    private static function guard(callable $fn): JsonResponse
    {
        try {
            return $fn();
        } catch (OutboxRefused $e) {
            return Envelope::error($e->status, $e->reason, $e->getMessage(), $e->field);
        }
    }

    private static function id(string $id): int
    {
        abort_unless(preg_match('/^\d{1,18}$/', $id) === 1, 404);

        return (int) $id;
    }
}
