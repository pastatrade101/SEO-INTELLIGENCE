<?php

namespace App\Assistant;

use App\Models\WhatsAppBotSession;
use Illuminate\Support\Carbon;

/**
 * The assistant's words (config/whatsapp_assistant.php) as WhatsApp messages:
 * plain text, up to three reply buttons, or a list. Every title is cut to
 * WhatsApp's limits here, so a long name or a later copy edit can never make
 * WhatsApp refuse a message.
 */
final class Script
{
    public const BUTTON_TITLE = 20;

    public const ROW_TITLE = 24;

    public const ROW_DESCRIPTION = 72;

    public const LIST_BUTTON = 20;

    public const SECTION_TITLE = 24;

    public const INTERACTIVE_BODY = 1024;

    public const TEXT_BODY = 4096;

    public const FOOTER = 60;

    public const CAPTION = 1024;

    public const ID = 200;

    public const LANGUAGES = ['en', 'sw'];

    /** One line of the assistant's copy, with :placeholders filled. */
    public function say(string $lang, string $key, array $replace = []): string
    {
        $text = config("whatsapp_assistant.copy.$lang.$key");
        if (! is_string($text)) {
            $text = (string) config("whatsapp_assistant.copy.en.$key", '');
        }
        foreach ($replace as $name => $value) {
            $text = str_replace(':'.$name, (string) $value, $text);
        }

        return $text;
    }

    /** @return mixed the raw copy entry (arrays for steps, services, labels) */
    public function copy(string $lang, string $key): mixed
    {
        return config("whatsapp_assistant.copy.$lang.$key") ?? config("whatsapp_assistant.copy.en.$key");
    }

    /** @return array{type: string, text: string, previewUrl?: bool} */
    public function text(string $body, bool $preview = false): array
    {
        $out = ['type' => 'text', 'text' => self::cut($body, self::TEXT_BODY)];
        if ($preview) {
            $out['previewUrl'] = true;
        }

        return $out;
    }

    /**
     * A photo or video by link: WhatsApp fetches it once, and the customer gets
     * it as a normal photo or video message.
     *
     * @return array{type: string, link: string, caption?: string}
     */
    public function media(string $kind, string $link, ?string $caption = null): array
    {
        $out = ['type' => $kind === 'video' ? 'video' : 'image', 'link' => $link];
        if (filled($caption)) {
            $out['caption'] = self::cut((string) $caption, self::CAPTION);
        }

        return $out;
    }

    /**
     * @param  array<string, string>  $buttons  id => title, at most three
     * @return array{type: string, interactive: array<string, mixed>}
     */
    public function buttons(string $lang, string $body, array $buttons): array
    {
        $list = [];
        foreach (array_slice($buttons, 0, 3, true) as $id => $title) {
            $list[] = ['type' => 'reply', 'reply' => ['id' => self::cut((string) $id, self::ID), 'title' => self::cut($title, self::BUTTON_TITLE)]];
        }

        return ['type' => 'interactive', 'interactive' => [
            'type' => 'button',
            'body' => ['text' => self::cut($body, self::INTERACTIVE_BODY)],
            'footer' => ['text' => self::cut($this->say($lang, 'footer'), self::FOOTER)],
            'action' => ['buttons' => $list],
        ]];
    }

    /**
     * @param  array<string, array<string, array{0: string, 1?: string}>>  $sections  section title => [row id => [title, description]]
     * @return array{type: string, interactive: array<string, mixed>}
     */
    public function list(string $lang, string $body, string $button, array $sections): array
    {
        $out = [];
        $rows = 0;
        foreach ($sections as $title => $items) {
            // A title is needed only when there are several sections.
            $section = (string) $title !== '' ? ['title' => self::cut((string) $title, self::SECTION_TITLE), 'rows' => []] : ['rows' => []];
            foreach ($items as $id => $row) {
                if ($rows >= 10) {
                    break 2;
                }
                $r = ['id' => self::cut((string) $id, self::ID), 'title' => self::cut($row[0], self::ROW_TITLE)];
                if (filled($row[1] ?? null)) {
                    $r['description'] = self::cut($row[1], self::ROW_DESCRIPTION);
                }
                $section['rows'][] = $r;
                $rows++;
            }
            $out[] = $section;
        }
        $out = array_values(array_filter($out, fn ($s) => $s['rows'] !== []));

        return ['type' => 'interactive', 'interactive' => [
            'type' => 'list',
            'body' => ['text' => self::cut($body, self::INTERACTIVE_BODY)],
            'footer' => ['text' => self::cut($this->say($lang, 'footer'), self::FOOTER)],
            'action' => ['button' => self::cut($button, self::LIST_BUTTON), 'sections' => $out],
        ]];
    }

    /** A service's name in the chat's language. */
    public function serviceTitle(string $lang, string $service): string
    {
        return (string) ($this->copy($lang, 'services')[$service][0] ?? $service);
    }

    /** An answer's title in the chat's language, for summaries and alerts. */
    public function optionTitle(string $lang, string $step, string $key): string
    {
        $option = $this->copy($lang, 'steps')[$step]['options'][$key] ?? $key;

        return is_array($option) ? (string) $option[0] : (string) $option;
    }

    /**
     * The answers so far, in order, as [field, label, value]: the service, each
     * of its questions that has an answer, then the name. Field is "service",
     * a step name, or "name"; the change list uses it.
     *
     * @return list<array{0: string, 1: string, 2: string}>
     */
    public function summary(WhatsAppBotSession $s, string $lang): array
    {
        $labels = (array) $this->copy($lang, 'labels');
        $service = $s->answer('service');
        if (! is_string($service)) {
            return [];
        }
        $out = [['service', (string) ($labels['service'] ?? 'Service'), $this->serviceTitle($lang, $service)]];
        foreach ((array) config("whatsapp_assistant.services.$service", []) as $step) {
            $def = (array) config("whatsapp_assistant.steps.$step", []);
            $key = (string) ($def['answer'] ?? $step);
            if (! array_key_exists($key, $s->answers ?? [])) {
                continue;
            }
            $value = $s->answer($key);
            $text = match ($def['type'] ?? 'text') {
                'list', 'buttons' => is_string($value) ? $this->optionTitle($lang, $step, $value) : '—',
                'url' => is_string($value) && $value !== '' ? $value : (string) ($this->copy($lang, 'steps')[$step]['skip'] ?? '—'),
                default => is_string($value) && $value !== '' ? self::cut($value, 200) : '—',
            };
            $out[] = [$step, (string) ($labels[$key] ?? ucfirst($key)), $text];
        }
        if (is_string($s->answer('name')) && $s->answer('name') !== '') {
            $out[] = ['name', (string) ($labels['name'] ?? 'Name'), $s->answer('name')];
        }

        return $out;
    }

    /**
     * "Asha" from the WhatsApp profile name "Asha M. 🌸": the first word, when
     * it reads like a name. Null when there is nothing friendly to call them.
     */
    public static function firstName(?string $profile): ?string
    {
        $clean = trim(preg_replace('/[^\p{L}\p{M}\s\'-]+/u', ' ', (string) $profile));
        $first = preg_split('/\s+/u', $clean)[0] ?? '';

        return mb_strlen($first) >= 2 && mb_strlen($first) <= 20 ? mb_convert_case($first, MB_CASE_TITLE) : null;
    }

    /** "usually within a few hours" in working hours, else "on the next working day". */
    public function replyTime(string $lang, ?Carbon $now = null): string
    {
        $h = (array) config('whatsapp_assistant.hours');
        $now = ($now ?? now())->copy()->setTimezone($h['timezone'] ?? 'Africa/Dar_es_Salaam');
        $open = in_array((int) $now->isoWeekday(), (array) ($h['days'] ?? [1, 2, 3, 4, 5, 6]), true)
            && $now->hour >= (int) ($h['from'] ?? 8) && $now->hour < (int) ($h['to'] ?? 20);

        return $this->say($lang, $open ? 'reply_soon' : 'reply_later');
    }

    /** At most $max characters, cut at a word where one is near, with "…". */
    public static function cut(string $value, int $max): string
    {
        $value = trim($value);
        if (mb_strlen($value) <= $max) {
            return $value;
        }
        $cut = mb_substr($value, 0, $max - 1);
        $space = mb_strrpos($cut, ' ');
        if ($space !== false && $space > $max * 0.6) {
            $cut = mb_substr($cut, 0, $space);
        }

        return rtrim($cut, ' ,.;:-·').'…';
    }

    /** The language a first message was written in: Kiswahili when it uses its everyday words. */
    public static function detectLanguage(string $text): string
    {
        $words = preg_split('/[^\p{L}]+/u', mb_strtolower($text), -1, PREG_SPLIT_NO_EMPTY);
        $sw = array_flip((array) config('whatsapp_assistant.swahili_words'));
        foreach ($words as $w) {
            if (isset($sw[$w])) {
                return 'sw';
            }
        }

        return 'en';
    }

    public static function language(WhatsAppBotSession $s): string
    {
        return in_array($s->language, self::LANGUAGES, true) ? $s->language : 'en';
    }
}
