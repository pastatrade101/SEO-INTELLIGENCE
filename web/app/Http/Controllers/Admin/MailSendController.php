<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Mailbox\Outbox;
use App\Mailbox\OutboxRefused;
use App\Mailbox\Reader;
use App\Models\MailOutbox;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/**
 * Admin → Mail: writing, replying and forwarding (mail module step 2). The
 * composer talks to these in JSON. Every sent message first waits the "Undo
 * send" seconds; drafts and the outbox are each person's own.
 */
class MailSendController extends Controller
{
    public function send(Request $request, Outbox $outbox): JsonResponse
    {
        $v = $request->validate(Outbox::rules());

        return self::guard(function () use ($v, $request, $outbox) {
            [$row, $replay] = $outbox->queue($v, (int) $request->user()->id, max(0, (int) config('mailbox.undo_seconds', 10)));
            $row->load('account:id,email_address');

            return response()->json(['id' => (string) $row->id, 'status' => $row->status, 'item' => Outbox::items([$row])[0], 'replay' => $replay], $replay ? 200 : 202);
        });
    }

    public function draft(Request $request, Outbox $outbox): JsonResponse
    {
        $v = $request->validate(Outbox::rules());

        return self::guard(fn () => response()->json(['id' => (string) $outbox->saveDraft($v, (int) $request->user()->id)->id]));
    }

    public function discard(Request $request, string $outboxId, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $outboxId, $outbox) {
            $outbox->discardDraft(self::own($request, $outboxId));

            return response()->json(['ok' => true]);
        });
    }

    public function undo(Request $request, string $outboxId, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $outboxId, $outbox) {
            $row = $outbox->undo(self::own($request, $outboxId))->load('account:id,email_address');

            return response()->json(['item' => Outbox::items([$row])[0]]);
        });
    }

    public function retry(Request $request, string $outboxId, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $outboxId, $outbox) {
            $outbox->retry(self::own($request, $outboxId), $request->boolean('confirm_maybe_sent'));

            return response()->json(['ok' => true]);
        });
    }

    public function cancel(Request $request, string $outboxId, Outbox $outbox): JsonResponse
    {
        return self::guard(function () use ($request, $outboxId, $outbox) {
            $outbox->cancel(self::own($request, $outboxId));

            return response()->json(['ok' => true]);
        });
    }

    public function upload(Request $request, Outbox $outbox): JsonResponse
    {
        $request->validate(['file' => ['required', 'file', 'max:'.(Outbox::MAX_FILE / 1024)]], ['file.max' => 'A file can be at most 15 MB.', 'file.uploaded' => 'The file did not arrive. A file can be at most 15 MB.']);
        $file = $request->file('file');

        return self::guard(function () use ($file, $request, $outbox) {
            $u = $outbox->upload((int) $request->user()->id, (string) $file->getClientOriginalName(), (string) $file->getClientMimeType(), (string) $file->getRealPath(), true);

            return response()->json(['id' => (string) $u->id, 'filename' => $u->filename, 'size_bytes' => $u->size_bytes, 'content_type' => $u->content_type], 201);
        });
    }

    public function contacts(Request $request, Reader $reader): JsonResponse
    {
        $q = trim((string) $request->query('q', ''));

        return response()->json(['contacts' => mb_strlen($q) < 2 ? [] : $reader->contacts(mb_substr($q, 0, 100))]);
    }

    public function outbox(Request $request): JsonResponse
    {
        return response()->json(['items' => Outbox::listFor((int) $request->user()->id)]);
    }

    private static function own(Request $request, string $id): MailOutbox
    {
        abort_unless(preg_match('/^\d{1,18}$/', $id) === 1, 404);

        return MailOutbox::where('user_id', $request->user()->id)->findOrFail((int) $id);
    }

    private static function guard(callable $fn): JsonResponse
    {
        try {
            return $fn();
        } catch (OutboxRefused $e) {
            return response()->json(['message' => $e->getMessage(), 'code' => $e->reason, 'field' => $e->field], $e->status);
        }
    }
}
