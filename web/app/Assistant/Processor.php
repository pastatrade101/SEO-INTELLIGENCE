<?php

namespace App\Assistant;

use App\Connect\Connect;
use App\Connect\ConnectError;
use App\Models\WhatsAppBotEvent;
use App\Models\WhatsAppBotMessage;
use App\Models\WhatsAppBotSession;
use Illuminate\Contracts\Cache\Lock;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use RuntimeException;
use Throwable;

/**
 * Runs one chat (docs/whatsapp-assistant.md): its waiting events in the order
 * Connect delivered them, then the replies they produced. One chat at a time
 * (a lock per chat), so two quick taps are answered in order.
 *
 * - message.received: the customer wrote; the assistant answers (or stays
 *   quiet when a person has the chat, the request is already sent, or the
 *   number is the owner's).
 * - message.sent with an id the assistant did not send: a person replied
 *   (from Connect or the phone app), so the assistant steps aside.
 * - message.failed for one of the assistant's replies: recorded on it (and
 *   on the work sample, when WhatsApp could not fetch or show its file).
 *
 * Each event is handled in one transaction with the replies it queues, so a
 * crash or retry never answers twice. An event that keeps failing is set
 * aside after a few tries, so one bad event cannot block a chat.
 */
final class Processor
{
    public const MAX_EVENT_ATTEMPTS = 5;

    public function __construct(
        private readonly Conversation $conversation,
        private readonly Outbox $outbox,
        private readonly Connect $connect,
        private readonly Leads $leads,
    ) {}

    public static function lock(string $conversationId, int $seconds = 150): Lock
    {
        return Cache::lock('whatsapp-assistant:'.$conversationId, $seconds);
    }

    /** @throws RuntimeException when the chat is busy or something must be retried */
    public function run(string $conversationId): void
    {
        $lock = self::lock($conversationId);
        if (! $lock->block(10)) {
            throw new RuntimeException('whatsapp assistant: chat busy, retrying');
        }
        try {
            $events = WhatsAppBotEvent::query()
                ->where('conversation_id', $conversationId)
                ->whereNull('processed_at')
                ->orderBy('id')
                ->get();
            foreach ($events as $event) {
                if (! $this->handle($event)) {
                    break;
                }
            }
            $this->outbox->flush($conversationId);
        } finally {
            $lock->release();
        }
    }

    /** @return bool false when the event must wait (later events wait with it) */
    private function handle(WhatsAppBotEvent $event): bool
    {
        $event->forceFill(['attempts' => $event->attempts + 1])->save();
        try {
            $done = match ($event->event) {
                'message.received' => $this->received($event),
                'message.sent' => $this->sent($event),
                'message.failed' => $this->failed($event),
                default => true,
            };
            if (! $done) {
                return false;
            }
        } catch (Throwable $e) {
            $event->forceFill(['error' => mb_substr(class_basename($e).': '.$e->getMessage(), 0, 300)])->save();
            if ($event->attempts < self::MAX_EVENT_ATTEMPTS) {
                throw new RuntimeException('whatsapp assistant: event '.$event->id.' failed, retrying', 0, $e);
            }
            Log::error('whatsapp assistant: event set aside after repeated failures', ['event' => $event->id, 'error' => mb_substr($e->getMessage(), 0, 300)]);
        }
        if ($event->processed_at === null) {
            $event->forceFill(['processed_at' => now()])->save();
        }

        return true;
    }

    // The customer wrote ------------------------------------------------------

    private function received(WhatsAppBotEvent $event): bool
    {
        $data = (array) $event->data;
        $in = Inbound::fromEvent($data);
        $conversationId = (string) $event->conversation_id;
        if (! config('whatsapp_assistant.on') || $in->from === '' || self::ignored($in->from)) {
            return true;
        }
        $stale = (int) config('whatsapp_assistant.stale_minutes', 60);
        if ($event->occurred_at !== null && $event->occurred_at->lt(now()->subMinutes($stale))) {
            Log::info('whatsapp assistant: a late message got no automatic answer', ['event' => $event->id]);

            return true;
        }

        $latest = WhatsAppBotSession::query()->where('conversation_id', $conversationId)->latest('id')->first();
        if ($latest?->status === 'active' && $this->expired($latest)) {
            $this->abandon($latest);
        }
        $restart = $in->replyId === 'menu' || ($in->replyId === null && in_array($in->normalized(), array_map([Inbound::class, 'normalize'], (array) config('whatsapp_assistant.keywords.menu')), true));
        $quietUntil = $latest?->ended_at?->copy()->addDays((int) config('whatsapp_assistant.quiet_days', 7));

        // A chat the assistant is in the middle of, or one left unfinished today whose old button they tapped.
        if ($latest !== null && ($latest->status === 'active'
            || ($latest->status === 'abandoned' && $in->replyId !== null && ! $restart && ! $latest->meta('released') && $latest->ended_at?->gt(now()->subDay())))) {
            return $this->answer($event, $latest, $in, function (WhatsAppBotSession $s) use ($in) {
                if ($s->status !== 'active') {
                    $s->forceFill(['status' => 'active', 'ended_at' => null, 'ended_reason' => null]);
                }

                return $this->conversation->reply($s, $in);
            });
        }

        // A request already sent, a person's chat or a "stop": quiet for a while, unless they ask for the menu.
        if ($latest !== null && in_array($latest->status, ['submitted', 'human', 'stopped'], true) && ! $restart && $quietUntil?->isFuture()) {
            return $this->answer($event, $latest, $in, function (WhatsAppBotSession $s) use ($in) {
                if ($s->status === 'submitted' && $in->readable() && ! $s->meta('followed_up') && ! $s->meta('person_replied')) {
                    $s->meta = [...($s->meta ?? []), 'followed_up' => true];

                    return $this->conversation->followUp($s);
                }

                return [];
            });
        }

        // A new conversation, unless a person has been writing to this customer lately.
        // (Not when the owner let the assistant answer this customer again from the admin.)
        if (! $restart && ! $latest?->meta('released') && $this->personChat($conversationId)) {
            WhatsAppBotSession::create([
                'conversation_id' => $conversationId,
                'phone' => $in->from,
                'contact_name' => $in->contactName,
                'language' => Script::detectLanguage($in->text),
                'status' => 'human',
                'step' => 'menu',
                'answers' => [],
                'ended_reason' => 'existing_chat',
                'ended_at' => now(),
                'last_inbound_at' => $event->occurred_at ?? now(),
            ]);

            return true;
        }
        $previous = $latest;
        $name = $previous?->answer('name');

        // Kiswahili when the message reads as Kiswahili, else the language they used last time.
        $language = $in->replyId === null && Script::detectLanguage($in->text) === 'sw' ? 'sw' : ($previous?->language ?? 'en');

        return DB::transaction(function () use ($event, $in, $conversationId, $previous, $name, $language) {
            $session = WhatsAppBotSession::create([
                'conversation_id' => $conversationId,
                'phone' => $in->from,
                'contact_name' => $in->contactName,
                'language' => $language,
                'status' => 'active',
                'step' => 'menu',
                'answers' => filled($name) ? ['name' => $name] : [],
                'meta' => [],
                'retries' => 0,
                'bot_messages' => 0,
                'last_inbound_at' => $event->occurred_at ?? now(),
            ]);
            $this->queue($session, 'seo-portal-wa-bot-'.$event->event_id, $this->conversation->open($session, $in, $previous));
            $event->forceFill(['processed_at' => now()])->save();

            return true;
        });
    }

    /**
     * @param  callable(WhatsAppBotSession): list<array{kind: string, payload: array<string, mixed>}>  $decide
     */
    private function answer(WhatsAppBotEvent $event, WhatsAppBotSession $session, Inbound $in, callable $decide): bool
    {
        return DB::transaction(function () use ($event, $session, $in, $decide) {
            $s = WhatsAppBotSession::query()->lockForUpdate()->findOrFail($session->id);
            $s->last_inbound_at = $event->occurred_at ?? now();
            if ($in->contactName !== null) {
                $s->contact_name = $in->contactName;
            }
            $this->queue($s, 'seo-portal-wa-bot-'.$event->event_id, $decide($s));
            $event->forceFill(['processed_at' => now()])->save();

            return true;
        });
    }

    /**
     * Saves the session with its new replies in the outbox. Keys come from what
     * caused them (the event, or the reminder), so a retry adds none.
     *
     * @param  list<array{kind: string, payload: array<string, mixed>}>  $replies
     */
    private function queue(WhatsAppBotSession $s, string $keyPrefix, array $replies): void
    {
        foreach (array_values($replies) as $n => $reply) {
            $message = WhatsAppBotMessage::firstOrCreate(['idempotency_key' => $keyPrefix.'-'.$n], [
                'session_id' => $s->id,
                'conversation_id' => $s->conversation_id,
                'to' => $s->phone,
                'kind' => $reply['kind'],
                'payload' => $reply['payload'],
            ]);
            if ($message->wasRecentlyCreated) {
                $s->bot_messages++;
                $s->last_bot_at = now();
                $s->reminded_at = null;
            }
        }
        $s->save();
    }

    // The minute's housekeeping (whatsapp:assistant) ------------------------------

    /**
     * One reminder to a customer who went quiet mid-chat: the question they
     * stopped at, once. Skipped when the chat is busy or no longer waiting.
     */
    public function remind(WhatsAppBotSession $session): bool
    {
        $lock = self::lock($session->conversation_id);
        if (! $lock->get()) {
            return false;
        }
        try {
            return DB::transaction(function () use ($session) {
                $s = WhatsAppBotSession::query()->lockForUpdate()->find($session->id);
                if ($s === null || ! self::dueForReminder($s)) {
                    return false;
                }
                $this->queue($s, 'seo-portal-wa-bot-remind-'.$s->id.'-'.$s->bot_messages, $this->conversation->remind($s));
                $s->forceFill(['reminded_at' => now()])->save();

                return true;
            });
        } finally {
            $lock->release();
        }
    }

    public static function dueForReminder(WhatsAppBotSession $s): bool
    {
        $after = (int) config('whatsapp_assistant.remind_after_minutes', 120);

        return $s->status === 'active'
            && $s->reminded_at === null
            && $s->last_bot_at !== null && $s->last_bot_at->lte(now()->subMinutes($after))
            // Waiting on the customer (a reply in the same second as their message counts as after it).
            && ($s->last_inbound_at === null || $s->last_inbound_at->lte($s->last_bot_at))
            && ($s->last_inbound_at === null || $s->last_inbound_at->gt(now()->subHours(22)))
            && $s->bot_messages < (int) config('whatsapp_assistant.max_messages', 14);
    }

    /** Closes a chat with no reply for the unfinished-chat time. */
    public function closeIfExpired(WhatsAppBotSession $session): bool
    {
        $lock = self::lock($session->conversation_id);
        if (! $lock->get()) {
            return false;
        }
        try {
            $s = WhatsAppBotSession::find($session->id);
            if ($s === null || $s->status !== 'active' || ! self::expired($s)) {
                return false;
            }
            $this->abandon($s);

            return true;
        } finally {
            $lock->release();
        }
    }

    // A message went out --------------------------------------------------------

    private function sent(WhatsAppBotEvent $event): bool
    {
        $data = (array) $event->data;
        $wamid = (string) ($data['waMessageId'] ?? '');
        if ($wamid === '' || WhatsAppBotMessage::where('wa_message_id', $wamid)->exists()) {
            return true;
        }
        // One of the assistant's own replies may be in flight with its id not known yet: wait for it.
        $inFlight = WhatsAppBotMessage::where('conversation_id', $event->conversation_id)->where('status', 'sending')->exists();
        if ($inFlight && $event->created_at?->gt(now()->subMinutes(10))) {
            return false;
        }
        self::personReplied((string) $event->conversation_id);

        return true;
    }

    /** A person wrote to this number from the phone app. */
    public static function personRepliedTo(string $to): void
    {
        $phone = (string) preg_replace('/\D/', '', $to);
        $conversation = $phone !== '' ? WhatsAppBotSession::query()->where('phone', $phone)->latest('id')->value('conversation_id') : null;
        if ($conversation !== null) {
            self::personReplied((string) $conversation);
        }
    }

    /** A person wrote in the chat: the assistant stops asking, and sends no "Pastory has your request" note. */
    public static function personReplied(string $conversationId): void
    {
        $s = WhatsAppBotSession::query()->where('conversation_id', $conversationId)->latest('id')->first();
        if ($s === null) {
            return;
        }
        if ($s->status === 'active') {
            $s->forceFill(['status' => 'human', 'ended_reason' => 'person_replied', 'ended_at' => now()])->save();
        } elseif ($s->status === 'submitted' && ! $s->meta('person_replied')) {
            $s->forceFill(['meta' => [...($s->meta ?? []), 'person_replied' => true]])->save();
        }
    }

    private function failed(WhatsAppBotEvent $event): bool
    {
        $data = (array) $event->data;
        $wamid = (string) ($data['waMessageId'] ?? '');
        $row = $wamid !== '' ? WhatsAppBotMessage::where('wa_message_id', $wamid)->first() : null;
        if ($row !== null) {
            $why = trim(($data['errorCode'] ?? '').' '.($data['errorMessage'] ?? 'WhatsApp could not deliver it'));
            $row->forceFill(['status' => 'failed', 'error' => mb_substr($why, 0, 300)])->save();
            Log::warning('whatsapp assistant: WhatsApp did not deliver a reply', ['message' => $row->id, 'kind' => $row->kind, 'code' => $data['errorCode'] ?? null]);
            if ($row->kind === 'sample') {
                WorkSamples::failed((array) $row->payload, isset($data['errorCode']) ? (string) $data['errorCode'] : null, $why);
            }
        }

        return true;
    }

    // Helpers -----------------------------------------------------------------

    /**
     * Whether a person has written to this customer lately (any message from the
     * business that the assistant did not send). Then the assistant stays out.
     *
     * @throws ConnectError when Connect cannot be read (the event is retried)
     */
    private function personChat(string $conversationId): bool
    {
        $since = now()->subDays((int) config('whatsapp_assistant.existing_chat_days', 7));
        try {
            $messages = $this->connect->messages($conversationId, 50);
        } catch (ConnectError $e) {
            // Busy or unreachable: try again. Refused (a key without conversations:read): carry on.
            if ($e->status === 504 || ($e->status >= 500 && $e->reason !== 'connect_refused')) {
                throw $e;
            }
            Log::warning('whatsapp assistant: could not read the chat history, answering anyway', ['reason' => $e->reason]);

            return false;
        }
        foreach ($messages as $m) {
            if (strtoupper((string) ($m['direction'] ?? '')) !== 'OUTBOUND') {
                continue;
            }
            $at = isset($m['createdAt']) ? Carbon::parse((string) $m['createdAt']) : null;
            if ($at !== null && $at->lt($since)) {
                continue;
            }
            $wamid = (string) ($m['waMessageId'] ?? '');
            if ($wamid === '' || ! WhatsAppBotMessage::where('wa_message_id', $wamid)->exists()) {
                return true;
            }
        }

        return false;
    }

    /** No reply for the unfinished-chat time. */
    public static function expired(WhatsAppBotSession $s): bool
    {
        $last = collect([$s->last_inbound_at, $s->last_bot_at, $s->created_at])->filter()->max();

        return $last !== null && $last->lt(now()->subHours((int) config('whatsapp_assistant.abandon_after_hours', 6)));
    }

    /** Closes a chat the customer left, and tells the owner when they had chosen a service. */
    public function abandon(WhatsAppBotSession $s): void
    {
        $s->forceFill(['status' => 'abandoned', 'ended_reason' => 'no_reply', 'ended_at' => now()])->save();
        if (filled($s->answer('service'))) {
            $this->leads->unfinished($s);
        }
    }

    /** The owner's alert numbers and WHATSAPP_ASSISTANT_IGNORE never get the assistant. */
    public static function ignored(string $from): bool
    {
        $raw = (string) config('whatsapp_assistant.ignore').','.(string) config('mailbox.whatsapp_alerts.to');
        foreach (explode(',', $raw) as $part) {
            $d = (string) preg_replace('/\D/', '', $part);
            // Tanzanian numbers in any form (0752…, 752…, 255752…), others as written.
            if (preg_match('/^(?:0|255)?([67]\d{8})$/', $d, $m)) {
                $d = '255'.$m[1];
            }
            if (strlen($d) >= 8 && $d === $from) {
                return true;
            }
        }

        return false;
    }
}
