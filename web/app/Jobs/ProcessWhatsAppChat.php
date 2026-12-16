<?php

namespace App\Jobs;

use App\Assistant\Outbox;
use App\Assistant\Processor;
use Illuminate\Contracts\Queue\ShouldBeUniqueUntilProcessing;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/**
 * Runs one WhatsApp chat through the assistant: its waiting Connect events,
 * then its replies (docs/whatsapp-assistant.md). Queued once per chat at a
 * time; a second event while this one waits joins it. Retried with short
 * pauses when Connect or WhatsApp is busy; the minute's whatsapp:assistant
 * run picks up anything left behind.
 */
class ProcessWhatsAppChat implements ShouldBeUniqueUntilProcessing, ShouldQueue
{
    use Queueable;

    public int $tries = 10;

    /** Under the database queue's 90-second retry_after, so a slow run is never started twice. */
    public int $timeout = 85;

    public int $uniqueFor = 300;

    public function __construct(public string $conversationId)
    {
        $this->onConnection('database');
        $this->onQueue('whatsapp-bot');
    }

    public function uniqueId(): string
    {
        return $this->conversationId;
    }

    /** @return list<int> */
    public function backoff(): array
    {
        return [5, 15, 30, 60, 120, 300];
    }

    public function handle(Processor $processor): void
    {
        $processor->run($this->conversationId);
        // Replies left over when the run's sending time ran out.
        if (Outbox::waiting($this->conversationId)) {
            self::dispatch($this->conversationId)->delay(1);
        }
    }
}
