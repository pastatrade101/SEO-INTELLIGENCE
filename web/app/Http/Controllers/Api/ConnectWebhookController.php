<?php

namespace App\Http\Controllers\Api;

use App\Assistant\WebhookSecret;
use App\Http\Controllers\Controller;
use App\Jobs\ProcessWhatsAppChat;
use App\Models\WhatsAppBotEvent;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * Makutano Connect's webhook for the WhatsApp assistant (docs/whatsapp-assistant.md):
 * POST /api/connect/events. Checks the signature, keeps each event once (by
 * Connect's event id, so a redelivery is a no-op) and queues the chat. The
 * answer is quick and carries nothing: the work happens on the queue.
 *
 * While the assistant is switched off, events are still checked and kept
 * (marked done), so the admin page can show the webhook works before it is on.
 */
class ConnectWebhookController extends Controller
{
    public const EVENTS = ['message.received', 'message.sent', 'message.failed'];

    public function __invoke(Request $request): JsonResponse
    {
        $secret = WebhookSecret::current();
        if ($secret === null) {
            return response()->json(['ok' => false, 'error' => 'not_set_up'], 503);
        }
        $body = $request->getContent();
        if (! WebhookSecret::verify($secret, $body, $request->header('X-Connect-Timestamp'), $request->header('X-Connect-Signature'), $request->header('X-Makutano-Signature'))) {
            Log::warning('whatsapp assistant: a webhook delivery had no valid signature', ['ip' => $request->ip()]);

            return response()->json(['ok' => false, 'error' => 'bad_signature'], 401);
        }
        $payload = json_decode($body, true);
        $id = is_array($payload) ? ($payload['id'] ?? null) : null;
        $event = is_array($payload) ? ($payload['event'] ?? null) : null;
        $data = is_array($payload) ? ($payload['data'] ?? null) : null;
        if (! is_string($id) || $id === '' || strlen($id) > 80 || ! is_string($event) || ! is_array($data)) {
            return response()->json(['ok' => false, 'error' => 'bad_payload'], 422);
        }
        if (! in_array($event, self::EVENTS, true)) {
            return response()->json(['ok' => true]);
        }
        $conversation = $data['conversationId'] ?? null;
        $conversation = is_string($conversation) && preg_match('/^[0-9a-f-]{36}$/i', $conversation) ? strtolower($conversation) : null;
        try {
            $occurred = isset($payload['occurredAt']) ? Carbon::parse((string) $payload['occurredAt']) : now();
        } catch (Throwable) {
            $occurred = now();
        }
        $on = (bool) config('whatsapp_assistant.on');

        $row = WhatsAppBotEvent::firstOrCreate(['event_id' => $id], [
            'event' => $event,
            'conversation_id' => $conversation,
            'data' => array_intersect_key($data, array_flip(['messageId', 'conversationId', 'customerId', 'from', 'to', 'type', 'text', 'contactName',
                'waMessageId', 'buttonPayload', 'status', 'errorCode', 'errorMessage'])),
            'occurred_at' => $occurred,
            'processed_at' => $on && $conversation !== null ? null : now(),
            'error' => $on ? null : 'assistant off',
        ]);
        if ($row->wasRecentlyCreated && $row->processed_at === null) {
            ProcessWhatsAppChat::dispatch($conversation);
        }

        return response()->json(['ok' => true]);
    }
}
