<?php

namespace App\Mailbox;

use Carbon\CarbonImmutable;
use Throwable;
use Webklex\PHPIMAP\Message;

/**
 * Reads a raw e-mail (RFC 5322) into what the mail module stores. Threading
 * uses only Message-ID, In-Reply-To and References.
 */
final class Mime
{
    public const MAX_TEXT = 100_000;

    public const MAX_HTML = 600_000;

    /**
     * @return array{key: string, in_reply_to: ?string, references: list<string>, from: array{name: string, address: string},
     *   to: list<array{name: string, address: string}>, cc: list<array{name: string, address: string}>,
     *   bcc: list<array{name: string, address: string}>, reply_to: list<array{name: string, address: string}>,
     *   subject: string, sent_at: ?CarbonImmutable, text: string, html: ?string, automatic: bool,
     *   attachments: list<array{part: int, filename: string, content_type: string, size_bytes: int, inline: bool, cid: ?string, content: string}>}
     */
    public static function parse(string $raw): array
    {
        try {
            $m = Message::fromString($raw);
        } catch (Throwable) {
            return self::fallback($raw);
        }

        $header = $m->getHeader();
        $text = self::safe(fn () => $m->hasTextBody() ? (string) $m->getTextBody() : '');
        $html = self::safe(fn () => $m->hasHTMLBody() ? (string) $m->getHTMLBody() : '');
        $attachments = [];
        foreach (self::safe(fn () => $m->getAttachments()->toArray(), []) as $i => $at) {
            $content = self::safe(fn () => (string) $at->getContent());
            $attachments[] = [
                'part' => $i,
                'filename' => self::cut(self::decodeWords((string) ($at->getName() ?: 'attachment-'.($i + 1))), 255),
                'content_type' => self::cut(strtolower((string) ($at->getContentType() ?: 'application/octet-stream')), 120),
                'size_bytes' => strlen($content),
                'inline' => strtolower((string) $at->getDisposition()) === 'inline',
                'cid' => is_string($at->id ?? null) ? trim($at->id, '<> ') : null,
                'content' => $content,
            ];
        }

        $from = self::addresses($m->get('from'))[0] ?? ['name' => '', 'address' => ''];
        $subject = self::cut(self::decodeWords((string) self::safe(fn () => (string) $m->getSubject())), 500);
        $date = self::safe(fn () => $m->getDate()?->toDate());
        $refs = self::ids((string) self::safe(fn () => implode(' ', (array) ($m->getReferences()?->toArray() ?? []))));
        $inReplyTo = self::ids((string) self::safe(fn () => (string) $m->getInReplyTo()))[0] ?? null;
        $auto = strtolower(trim((string) self::safe(fn () => (string) $header->get('auto_submitted'))));
        $precedence = strtolower(trim((string) self::safe(fn () => (string) $header->get('precedence'))));
        $html = $html !== '' ? $html : null;
        if ($text === '' && $html !== null) {
            $text = self::htmlToText($html);
        }

        return [
            'key' => self::key((string) self::safe(fn () => (string) $m->getMessageId()), $from['address'], $date, $subject, $text),
            'in_reply_to' => $inReplyTo,
            'references' => array_values(array_unique(array_merge($refs, $inReplyTo !== null ? [$inReplyTo] : []))),
            'from' => $from,
            'to' => self::addresses($m->get('to')),
            'cc' => self::addresses($m->get('cc')),
            'bcc' => self::addresses($m->get('bcc')),
            'reply_to' => self::addresses($m->get('reply_to')),
            'subject' => $subject,
            'sent_at' => $date ? CarbonImmutable::instance($date)->utc() : null,
            'text' => self::cut($text, self::MAX_TEXT),
            'html' => $html !== null && strlen($html) <= self::MAX_HTML ? $html : null,
            'automatic' => ($auto !== '' && $auto !== 'no') || in_array($precedence, ['bulk', 'junk', 'list', 'auto_reply'], true),
            'attachments' => $attachments,
        ];
    }

    /** Readable text from HTML: block ends become line breaks, tags go. */
    public static function htmlToText(string $html): string
    {
        $html = preg_replace('#<(script|style|head)\b[^>]*>.*?</\1>#is', '', $html) ?? '';
        $html = preg_replace('#<br\s*/?>#i', "\n", $html) ?? '';
        $html = preg_replace('#</(p|div|tr|li|h[1-6]|table|blockquote)>#i', "\n", $html) ?? '';
        $text = html_entity_decode(strip_tags($html), ENT_QUOTES | ENT_HTML5, 'UTF-8');
        $text = preg_replace("/[ \t\x{00A0}]+/u", ' ', $text) ?? '';
        $text = preg_replace("/ *\n */", "\n", $text) ?? '';

        return trim(preg_replace("/\n{3,}/", "\n\n", $text) ?? '');
    }

    /** One line for lists: the start of the text without quoted lines. */
    public static function snippet(string $text): string
    {
        $lines = array_filter(explode("\n", $text), fn ($l) => ! str_starts_with(ltrim($l), '>'));
        $one = trim(preg_replace('/\s+/u', ' ', implode(' ', $lines)) ?? '');

        return mb_substr($one, 0, 200);
    }

    /** "Re: Re: Fwd: Hello" → "Hello", for showing a conversation's subject. */
    public static function baseSubject(string $subject): string
    {
        $s = trim($subject);
        while (preg_match('/^(re|fw|fwd|aw|wg|sv|vs|tr)\s*(\[\d+\])?\s*:\s*/i', $s, $m)) {
            $s = trim(substr($s, strlen($m[0])));
        }

        return $s;
    }

    public static function decodeWords(string $s): string
    {
        if (! str_contains($s, '=?')) {
            return trim($s);
        }
        $d = @iconv_mime_decode($s, ICONV_MIME_DECODE_CONTINUE_ON_ERROR, 'UTF-8');

        return trim($d !== false ? $d : $s);
    }

    /** @return list<array{name: string, address: string}> */
    private static function addresses(mixed $attribute): array
    {
        $out = [];
        try {
            $list = $attribute === null ? [] : $attribute->toArray();
        } catch (Throwable) {
            return [];
        }
        foreach ((array) $list as $a) {
            $address = strtolower(trim((string) ($a->mail ?? '')));
            if ($address === '' || ! str_contains($address, '@')) {
                continue;
            }
            $name = trim(self::decodeWords((string) ($a->personal ?? '')), " \"'");
            $out[] = ['name' => self::cut($name === $address ? '' : $name, 200), 'address' => self::cut($address, 254)];
        }

        return $out;
    }

    /** @return list<string> Message-IDs without the angle brackets */
    private static function ids(string $s): array
    {
        preg_match_all('/<?([^<>\s,]+@[^<>\s,]+)>?/', $s, $m);

        return array_values(array_unique(array_map(fn ($id) => self::cut($id, 255), $m[1] ?? [])));
    }

    private static function key(string $messageId, string $from, mixed $date, string $subject, string $text): string
    {
        $id = trim($messageId, "<> \t");
        if ($id !== '' && strlen($id) <= 255) {
            return $id;
        }

        // No Message-ID: a stable stand-in from what does not change between reads.
        return 'hash:'.sha1(implode("\n", [$from, $date ? CarbonImmutable::instance($date)->utc()->toIso8601String() : '', $subject, mb_substr($text, 0, 4000)]));
    }

    private static function fallback(string $raw): array
    {
        [$head, $body] = array_pad(preg_split("/\r?\n\r?\n/", $raw, 2), 2, '');
        $headers = @iconv_mime_decode_headers($head, ICONV_MIME_DECODE_CONTINUE_ON_ERROR, 'UTF-8') ?: [];
        $get = fn (string $k) => is_array($headers[$k] ?? null) ? (string) $headers[$k][0] : (string) ($headers[$k] ?? '');
        preg_match('/([^<\s"]+@[^>\s"]+)/', $get('From'), $fm);
        $subject = self::cut($get('Subject'), 500);
        $text = self::cut(trim($body), self::MAX_TEXT);
        $date = strtotime($get('Date')) ?: null;
        $refs = self::ids($get('References').' '.$get('In-Reply-To'));

        return [
            'key' => self::key($get('Message-ID'), strtolower($fm[1] ?? ''), $date ? CarbonImmutable::createFromTimestamp($date) : null, $subject, $text),
            'in_reply_to' => self::ids($get('In-Reply-To'))[0] ?? null,
            'references' => $refs,
            'from' => ['name' => '', 'address' => strtolower($fm[1] ?? '')],
            'to' => [], 'cc' => [], 'bcc' => [], 'reply_to' => [],
            'subject' => $subject,
            'sent_at' => $date ? CarbonImmutable::createFromTimestamp($date)->utc() : null,
            'text' => $text,
            'html' => null,
            'automatic' => false,
            'attachments' => [],
        ];
    }

    private static function safe(callable $fn, mixed $default = ''): mixed
    {
        try {
            return $fn() ?? $default;
        } catch (Throwable) {
            return $default;
        }
    }

    private static function cut(string $s, int $max): string
    {
        $s = mb_scrub($s, 'UTF-8');

        return mb_strlen($s) > $max ? mb_substr($s, 0, $max) : $s;
    }
}
