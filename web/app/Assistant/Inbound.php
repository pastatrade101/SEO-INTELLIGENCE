<?php

namespace App\Assistant;

/**
 * One message a customer sent, from Connect's message.received event: what
 * they typed, or the title and id of the button or list row they tapped.
 */
final class Inbound
{
    /** Message types the assistant can read. Anything else (voice notes, photos, locations) goes to a person. */
    public const READABLE = ['text', 'interactive', 'button'];

    public function __construct(
        public readonly string $type,
        public readonly string $text,
        public readonly ?string $replyId,
        public readonly ?string $contactName,
        public readonly string $from,
    ) {}

    /** @param  array<string, mixed>  $data  the event's data */
    public static function fromEvent(array $data): self
    {
        $reply = $data['buttonPayload'] ?? null;

        return new self(
            type: strtolower((string) ($data['type'] ?? 'text')),
            text: trim(mb_substr((string) ($data['text'] ?? ''), 0, 2000)),
            replyId: is_string($reply) && $reply !== '' ? mb_substr($reply, 0, 200) : null,
            contactName: filled($data['contactName'] ?? null) ? mb_substr(trim((string) $data['contactName']), 0, 100) : null,
            from: (string) preg_replace('/\D/', '', (string) ($data['from'] ?? '')),
        );
    }

    public function readable(): bool
    {
        return in_array($this->type, self::READABLE, true) && ($this->text !== '' || $this->replyId !== null);
    }

    /** Lower case, one space between words, no emoji or punctuation at the ends: for matching typed answers. */
    public function normalized(): string
    {
        return self::normalize($this->text);
    }

    public static function normalize(string $text): string
    {
        $t = mb_strtolower(trim($text));
        $t = preg_replace('/[^\p{L}\p{N}\s\/&.+-]+/u', ' ', $t);
        $t = preg_replace('/\s+/u', ' ', $t);

        return trim($t, ' .-+/');
    }
}
