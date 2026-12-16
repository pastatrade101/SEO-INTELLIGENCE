<?php

namespace App\Assistant;

use App\Mailbox\Push;
use App\Models\QuoteRequest;
use App\Models\WhatsAppBotSession;
use App\Services\WhatsAppAlerts;

/**
 * What the owner hears from the assistant: a finished request (also kept in
 * /admin/quotes), a customer asking for a person, and a chat left unfinished.
 * Each is a WhatsApp alert (the quote alert) and a phone push that opens the
 * chat. Every step is safe to repeat: one quote per chat, and the alert and
 * push carry keys Connect uses to send each one once.
 */
final class Leads
{
    public const SCORE_LABELS = ['hot' => '🔥 Hot', 'warm' => 'Warm', 'cold' => 'Exploring'];

    public function __construct(
        private readonly Script $script,
        private readonly WhatsAppAlerts $alerts,
        private readonly Push $push,
    ) {}

    public function submit(WhatsAppBotSession $s): QuoteRequest
    {
        $quote = QuoteRequest::firstOrCreate(['whatsapp_session_id' => $s->id], [
            'source' => 'whatsapp',
            'scan_id' => $s->scan_id,
            'host' => is_string($s->answer('site')) && $s->answer('site') !== '' ? $s->answer('site') : null,
            'name' => Script::cut((string) ($s->answer('name') ?: ($s->contact_name ?: 'WhatsApp customer')), 100),
            'email' => null,
            'phone' => '+'.$s->phone,
            'message' => $this->message($s),
            'issues' => [],
            'delivery' => 'whatsapp',
        ]);
        $name = (string) $quote->name;
        $this->tell($s, 'request', 'New WhatsApp request from '.$name.($s->score === 'hot' ? ' 🔥' : ''), $this->details($s));

        return $quote;
    }

    public function handoff(WhatsAppBotSession $s, string $reason): void
    {
        $who = $this->who($s);
        $title = match ($reason) {
            'media' => 'WhatsApp: '.$who.' sent a voice note or file',
            'stuck', 'limit' => 'WhatsApp: '.$who.' needs you (the assistant could not help)',
            default => 'WhatsApp: '.$who.' wants to talk to you',
        };
        $this->tell($s, 'person', $title, $this->details($s));
    }

    public function unfinished(WhatsAppBotSession $s): void
    {
        $step = $this->stepLabel($s->step);
        $this->tell($s, 'unfinished', 'Unfinished WhatsApp chat: '.$this->who($s), $this->details($s).($step !== null ? ' · stopped at: '.$step : ''));
    }

    /** "Website · Online shop · This month · +255…": the owner's one-line view of a lead, in English. */
    public function details(WhatsAppBotSession $s): string
    {
        $parts = [];
        foreach ($this->script->summary($s, 'en') as [$field, , $value]) {
            if ($field !== 'name') {
                $parts[] = $value;
            }
        }
        if ($s->score !== null) {
            $parts[] = self::SCORE_LABELS[$s->score] ?? $s->score;
        }
        $parts[] = '+'.$s->phone;

        return implode(' · ', $parts);
    }

    public function link(WhatsAppBotSession $s): string
    {
        return url('/admin/whatsapp?lead='.$s->id);
    }

    /** The question a step asks, in English: "When to start" for timeline. */
    public function stepLabel(?string $step): ?string
    {
        return match ($step) {
            null, 'done' => null,
            'menu' => 'choosing a service',
            'name' => 'their name',
            'confirm' => 'sending the request',
            'change' => 'changing an answer',
            default => (string) (config('whatsapp_assistant.copy.en.labels.'.(config("whatsapp_assistant.steps.$step.answer") ?? $step)) ?? $step),
        };
    }

    private function who(WhatsAppBotSession $s): string
    {
        return (string) ($s->answer('name') ?: ($s->contact_name ?: '+'.$s->phone));
    }

    /** The request as the owner reads it in /admin/quotes: every answer, one per line, in English. */
    private function message(WhatsAppBotSession $s): string
    {
        $lines = array_map(fn ($row) => $row[1].': '.$row[2], $this->script->summary($s, 'en'));
        if ($s->score !== null) {
            $lines[] = 'Lead: '.(self::SCORE_LABELS[$s->score] ?? $s->score);
        }
        $lines[] = 'Chat language: '.($s->language === 'sw' ? 'Kiswahili' : 'English');

        return implode("\n", $lines);
    }

    private function tell(WhatsAppBotSession $s, string $kind, string $title, string $details): void
    {
        $this->alerts->assistant('wa-'.$s->id.'-'.$kind, $title, $details, $this->link($s));
        $this->push->lead($title, $details, $s->conversation_id, 'seo-portal-wa-lead-'.$s->id.'-'.$kind);
    }
}
