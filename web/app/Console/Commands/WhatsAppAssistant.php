<?php

namespace App\Console\Commands;

use App\Assistant\Processor;
use App\Jobs\ProcessWhatsAppChat;
use App\Models\WhatsAppBotEvent;
use App\Models\WhatsAppBotMessage;
use App\Models\WhatsAppBotSession;
use Illuminate\Console\Command;

/**
 * The WhatsApp assistant's minute (docs/whatsapp-assistant.md), run every
 * minute in the web container: re-queues chats whose events or replies were
 * left behind, sends the one reminder to customers who went quiet mid-chat,
 * closes chats left unfinished (telling the owner when a service was
 * chosen), and deletes old event and outbox rows. Prints counts only.
 */
class WhatsAppAssistant extends Command
{
    protected $signature = 'whatsapp:assistant';

    protected $description = 'WhatsApp assistant upkeep: retries, reminders, unfinished chats, old rows';

    public function handle(Processor $processor): int
    {
        $pruned = WhatsAppBotEvent::query()->whereNotNull('processed_at')->where('processed_at', '<', now()->subDays(30))->delete()
            + WhatsAppBotMessage::query()->whereIn('status', ['sent', 'failed'])->where('created_at', '<', now()->subDays(90))->delete();

        if (! config('whatsapp_assistant.on')) {
            $this->line("WhatsApp assistant is off. Pruned $pruned old rows.");

            return self::SUCCESS;
        }

        $stuck = WhatsAppBotEvent::query()->whereNull('processed_at')->whereNotNull('conversation_id')
            ->where('created_at', '<', now()->subMinute())->distinct()->pluck('conversation_id')
            ->merge(WhatsAppBotMessage::query()->whereIn('status', ['pending', 'sending'])
                ->where('updated_at', '<', now()->subMinute())->distinct()->pluck('conversation_id'))
            ->unique()->values();
        foreach ($stuck as $conversation) {
            ProcessWhatsAppChat::dispatch((string) $conversation);
        }

        $reminded = 0;
        $after = (int) config('whatsapp_assistant.remind_after_minutes', 120);
        $due = WhatsAppBotSession::query()->where('status', 'active')->whereNull('reminded_at')
            ->where('last_bot_at', '<=', now()->subMinutes($after))->limit(50)->get();
        foreach ($due as $s) {
            if (Processor::dueForReminder($s) && $processor->remind($s)) {
                ProcessWhatsAppChat::dispatch($s->conversation_id);
                $reminded++;
            }
        }

        $closed = 0;
        $hours = (int) config('whatsapp_assistant.abandon_after_hours', 6);
        $old = WhatsAppBotSession::query()->where('status', 'active')->where('updated_at', '<', now()->subHours($hours))->limit(50)->get();
        foreach ($old as $s) {
            if (Processor::expired($s) && $processor->closeIfExpired($s)) {
                $closed++;
            }
        }

        $this->line("WhatsApp assistant: {$stuck->count()} chats re-queued, $reminded reminded, $closed closed unfinished, $pruned old rows pruned.");

        return self::SUCCESS;
    }
}
