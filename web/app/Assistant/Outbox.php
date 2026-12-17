<?php

namespace App\Assistant;

use App\Connect\Connect;
use App\Connect\ConnectError;
use App\Models\WhatsAppBotMessage;
use App\Models\WhatsAppBotSession;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Sleep;
use RuntimeException;

/**
 * Sends the assistant's queued replies of one chat, oldest first, each with
 * its own Idempotency-Key, so a retry never sends one twice. A reply is
 * marked "sending" before the call: a person's reply that shows up while one
 * is in flight is not mistaken for someone taking over.
 *
 * A refusal that will not change (bad message, no credits, the 24-hour window
 * closed) fails that reply and the rest still go. Anything else (Connect or
 * WhatsApp busy or unreachable) stops here and is retried, keeping the order.
 *
 * Work samples: WhatsApp downloads a photo before delivering it, so a
 * question sent right after could arrive first. The first message after
 * samples waits until samples_pause_seconds have passed since the last one.
 * A sample WhatsApp refuses because of its file is set aside (WorkSamples).
 */
final class Outbox
{
    public const MAX_ATTEMPTS = 6;

    /** Seconds one run may spend sending; what is left goes in the next run (the job's time limit is short). */
    public const BUDGET_SECONDS = 35;

    /** Meta's codes for a message that will never be accepted as it is. */
    private const PERMANENT_META = '/\(#(100|131008|131009|131021|131026|131045|131047|131051|132\d{3})\)/';

    public function __construct(private readonly Connect $connect) {}

    /** Whether a chat still has replies to send. */
    public static function waiting(string $conversationId): bool
    {
        return WhatsAppBotMessage::query()->where('conversation_id', $conversationId)->whereIn('status', ['pending', 'sending'])->exists();
    }

    /** @return int replies sent @throws RuntimeException when a reply must be retried later */
    public function flush(string $conversationId): int
    {
        $sent = 0;
        $rows = WhatsAppBotMessage::query()
            ->where('conversation_id', $conversationId)
            ->whereIn('status', ['pending', 'sending'])
            ->orderBy('id')
            ->get();

        $started = microtime(true);
        foreach ($rows as $row) {
            if ($sent > 0 && microtime(true) - $started > self::BUDGET_SECONDS) {
                break;
            }
            if ($row->kind !== 'sample') {
                $this->afterSamples($row);
            }
            $row->forceFill(['status' => 'sending', 'attempts' => $row->attempts + 1])->save();
            try {
                $wamid = $this->connect->send($row->to, $row->payload, $row->idempotency_key, $row->conversation_id);
            } catch (ConnectError $e) {
                if (self::permanent($e) || $row->attempts >= self::MAX_ATTEMPTS) {
                    $row->forceFill(['status' => 'failed', 'error' => mb_substr($e->reason.': '.$e->getMessage(), 0, 300)])->save();
                    Log::warning('whatsapp assistant: a reply could not be sent', ['message' => $row->id, 'kind' => $row->kind, 'reason' => $e->reason, 'status' => $e->status]);
                    if ($row->kind === 'sample' && $e->status < 500 && $e->status !== 402 && $e->status !== 429) {
                        WorkSamples::failed((array) $row->payload, null, $e->getMessage());
                    }

                    continue;
                }
                $row->forceFill(['status' => 'pending', 'error' => mb_substr($e->reason.': '.$e->getMessage(), 0, 300)])->save();

                throw new RuntimeException('whatsapp assistant: Connect could not take a reply yet ('.$e->reason.'), retrying', 0, $e);
            }
            $row->forceFill(['status' => 'sent', 'wa_message_id' => $wamid, 'sent_at' => now(), 'error' => null])->save();
            WhatsAppBotSession::whereKey($row->session_id)->update(['last_bot_at' => now()]);
            $sent++;
        }

        return $sent;
    }

    /** Waits, when the message before this one was a sample sent only a moment ago. */
    private function afterSamples(WhatsAppBotMessage $row): void
    {
        $pause = (int) config('whatsapp_assistant.samples_pause_seconds', 5);
        if ($pause <= 0) {
            return;
        }
        $before = WhatsAppBotMessage::query()
            ->where('conversation_id', $row->conversation_id)
            ->where('id', '<', $row->id)
            ->where('status', 'sent')
            ->latest('id')
            ->first(['kind', 'sent_at']);
        if ($before?->kind !== 'sample' || $before->sent_at === null) {
            return;
        }
        $wait = $pause - max(0, (int) $before->sent_at->diffInSeconds(now()));
        if ($wait > 0) {
            Sleep::for(min($wait, $pause))->seconds();
        }
    }

    public static function permanent(ConnectError $e): bool
    {
        return match (true) {
            $e->status === 429, $e->status >= 500 && ! preg_match(self::PERMANENT_META, $e->getMessage()) => false,
            $e->reason === 'idempotency_conflict', $e->reason === 'whatsapp_not_connected', $e->reason === 'not_linked' => false,
            default => $e->status >= 400,
        };
    }
}
