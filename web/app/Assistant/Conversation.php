<?php

namespace App\Assistant;

use App\Models\WhatsAppBotSession;
use App\Models\WorkSample;
use App\Support\SiteAddress;
use InvalidArgumentException;

/**
 * The WhatsApp assistant's rules (docs/whatsapp-assistant.md): one question
 * at a time, tap-to-choose where it can, until the customer sends a request.
 * No AI: every reply is the next step of the script for what they chose.
 *
 * It changes the session in memory and returns the replies to send; the
 * Processor saves both together, so a retry never asks a question twice.
 * Steps: menu → the service's questions → name → confirm → done, with
 * change (edit one answer) between confirm and done.
 *
 * Work samples: a design pick ("Flyers & posters") gets a few photos of that
 * kind of work before the next question, once per chat; asking to see
 * examples gets a few too. Each photo is its own message (kind "sample").
 */
final class Conversation
{
    public function __construct(
        private readonly Script $script,
        private readonly SiteChecks $checks,
        private readonly Leads $leads,
        private readonly SiteAddress $addresses,
        private readonly WorkSamples $samples,
    ) {}

    /**
     * The first reply of a new session: a welcome and the menu, or straight
     * into a service the message named ("nahitaji website").
     *
     * @return list<array{kind: string, payload: array<string, mixed>}>
     */
    public function open(WhatsAppBotSession $s, Inbound $in, ?WhatsAppBotSession $previous): array
    {
        $lang = Script::language($s);
        $name = Script::firstName($in->contactName) ?? Script::firstName($previous?->answer('name'));
        $greeting = self::fill($this->script->say($lang, $previous !== null ? 'welcome_back' : 'welcome'), $name);
        $s->step = 'menu';

        if (! $in->readable()) {
            return $this->handoff($s, 'media');
        }
        $t = $in->normalized();
        if ($this->said($t, 'stop', exact: true)) {
            $this->end($s, 'stopped', 'stopped');

            return [];
        }
        if ($this->said($t, 'human')) {
            return $this->handoff($s, 'asked');
        }
        $faq = $this->faq($t, $lang);
        $prefix = $faq !== null ? $greeting."\n\n".$faq[1] : $greeting;
        // "Can I see your work?": a few samples first, then the welcome with the link.
        $shown = $faq !== null && $faq[0] === 'work' ? $this->showWork($s) : [];

        $service = $this->serviceIn($t);
        if ($service !== null) {
            $pitch = $this->choose($s, $service);

            return [...$shown, $this->ask($s, $s->step, $prefix."\n\n".$pitch, 'welcome')];
        }

        return [...$shown, $this->ask($s, 'menu', $prefix, 'welcome')];
    }

    /** @return list<array{kind: string, payload: array<string, mixed>}> */
    public function reply(WhatsAppBotSession $s, Inbound $in): array
    {
        $lang = Script::language($s);
        $id = $in->replyId;
        $t = $in->normalized();

        if ($s->bot_messages >= (int) config('whatsapp_assistant.max_messages', 14)) {
            return $this->handoff($s, 'limit');
        }
        if ($id === 'human' || $id === 'confirm:human' || $this->said($t, 'human')) {
            return $this->handoff($s, 'asked');
        }
        if ($id === null && $this->said($t, 'stop', exact: true)) {
            $this->end($s, 'stopped', 'stopped');

            return [$this->out('stopped', $this->script->text($this->script->say($lang, 'stopped')))];
        }
        $switch = match (true) {
            $id === 'lang:en', $id === null && $this->said($t, 'en', exact: true) => 'en',
            $id === 'lang:sw', $id === null && $this->said($t, 'sw', exact: true) => 'sw',
            default => null,
        };
        if ($switch !== null) {
            $s->language = $switch;
            $s->retries = 0;

            return [$this->ask($s, $s->step)];
        }
        if ($id === 'menu' || ($id === null && $this->said($t, 'menu', exact: true))) {
            $this->restart($s);

            return [$this->ask($s, 'menu')];
        }
        if (! $in->readable()) {
            return $this->handoff($s, 'media');
        }

        $step = (string) $s->step;
        $def = config("whatsapp_assistant.steps.$step");
        // A question asked in the middle (the price, how long): its prepared answer, then the
        // same question again. Not where the typed words are the answer itself.
        $freeText = in_array($step, ['name'], true) || in_array($def['type'] ?? null, ['text', 'url'], true);
        if ($id === null && ! $freeText && ($faq = $this->faq($t, $lang)) !== null) {
            return [...($faq[0] === 'work' ? $this->showWork($s) : []), $this->ask($s, $step, $faq[1], 'faq')];
        }

        return match (true) {
            $step === 'menu' => $this->onMenu($s, $in),
            $step === 'name' => $this->onName($s, $in),
            $step === 'confirm' => $this->onConfirm($s, $in),
            $step === 'change' => $this->onChange($s, $in),
            is_array($def) => $this->onStep($s, $in, $step, $def),
            default => [],
        };
    }

    /** The reminder: the question they stopped at, once more. @return list<array{kind: string, payload: array<string, mixed>}> */
    public function remind(WhatsAppBotSession $s): array
    {
        return [$this->ask($s, (string) $s->step, $this->script->say(Script::language($s), 'remind'), 'remind')];
    }

    /** After a request was sent, a second message gets one note that Pastory has it. */
    public function followUp(WhatsAppBotSession $s): array
    {
        return [$this->out('followup', $this->script->text($this->script->say(Script::language($s), 'followup')))];
    }

    // The steps --------------------------------------------------------------

    private function onMenu(WhatsAppBotSession $s, Inbound $in): array
    {
        $services = array_keys((array) config('whatsapp_assistant.services'));
        $service = null;
        if ($in->replyId !== null && str_starts_with($in->replyId, 'svc:')) {
            $service = substr($in->replyId, 4);
        } elseif ($in->replyId === null) {
            $service = $this->matchTitle($in->normalized(), $this->titles(fn (string $lang) => array_map(fn ($row) => $row[0], (array) $this->script->copy($lang, 'services'))))
                ?? $this->serviceIn($in->normalized());
            if ($service === null && preg_match('/^\d$/', $in->normalized()) && isset($services[(int) $in->normalized() - 1])) {
                $service = $services[(int) $in->normalized() - 1];
            }
        }
        if (! in_array($service, $services, true)) {
            return $this->retry($s);
        }
        $pitch = $this->choose($s, $service);

        return [$this->ask($s, $s->step, $pitch)];
    }

    /** @param  array<string, mixed>  $def */
    private function onStep(WhatsAppBotSession $s, Inbound $in, string $step, array $def): array
    {
        $lang = Script::language($s);
        $key = (string) ($def['answer'] ?? $step);
        $answers = $s->answers ?? [];

        switch ($def['type'] ?? 'text') {
            case 'list':
            case 'buttons':
                $options = (array) ($def['options'] ?? []);
                $choice = null;
                if ($in->replyId !== null && str_starts_with($in->replyId, "opt:$step:")) {
                    $choice = substr($in->replyId, strlen("opt:$step:"));
                } elseif ($in->replyId === null) {
                    $choice = $this->matchTitle($in->normalized(), $this->titles(function (string $l) use ($step, $options) {
                        $out = [];
                        foreach ($options as $o) {
                            $out[$o] = $this->script->optionTitle($l, $step, $o);
                        }

                        return $out;
                    }));
                    if ($choice === null && preg_match('/^\d$/', $in->normalized()) && isset($options[(int) $in->normalized() - 1])) {
                        $choice = $options[(int) $in->normalized() - 1];
                    }
                }
                if (! in_array($choice, $options, true)) {
                    return $this->retry($s);
                }
                $answers[$key] = $choice;
                if ($step === 'timeline') {
                    $s->score = config("whatsapp_assistant.score.$choice");
                }
                break;

            case 'url':
                $meta = $s->meta ?? [];
                if ($in->replyId === "skip:$step" || ($in->replyId === null && $this->said($in->normalized(), 'skip', exact: true))) {
                    $answers[$key] = '';
                    $meta['check'] = 'skipped';
                    $s->scan_id = null;
                } else {
                    $address = self::addressIn($in->text);
                    if ($address === null) {
                        return $this->retry($s, $this->script->say($lang, 'bad_url'));
                    }
                    try {
                        [$origin, $host] = $this->addresses->resolve($address);
                    } catch (InvalidArgumentException) {
                        return $this->retry($s, $this->script->say($lang, 'bad_url'));
                    }
                    $answers[$key] = $host;
                    $scan = $this->checks->start($origin, $host, $s->phone);
                    $s->scan_id = $scan?->id;
                    $meta['check'] = $scan !== null ? 'started' : 'none';
                }
                $s->meta = $meta;
                break;

            default:
                $text = trim(preg_replace('/\s+/u', ' ', $in->text));
                if (mb_strlen($text) < 8) {
                    return $this->retry($s, (string) ($this->script->copy($lang, 'steps')[$step]['too_short'] ?? $this->script->say($lang, 'retry')));
                }
                $answers[$key] = Script::cut($text, 600);
        }
        $s->answers = $answers;
        // A kind of design picked: a few samples of it, then the next question.
        $shown = $step === 'brand_need' ? $this->showPick($s, (string) $answers[$key]) : [];

        return [...$shown, ...$this->advance($s)];
    }

    private function onName(WhatsAppBotSession $s, Inbound $in): array
    {
        $name = null;
        if ($in->replyId === 'name:profile') {
            $name = self::cleanName((string) $s->contact_name);
        } elseif ($in->replyId === null) {
            $name = self::cleanName($in->text);
        }
        if ($name === null || $this->said(Inbound::normalize($name), 'yes', exact: true) || $this->said(Inbound::normalize($name), 'skip', exact: true)) {
            return $this->retry($s, (string) ($this->script->copy(Script::language($s), 'steps')['name']['bad'] ?? ''));
        }
        $s->answers = [...($s->answers ?? []), 'name' => $name];
        $this->stopEditing($s);
        $s->retries = 0;
        $s->step = 'confirm';

        return [$this->ask($s, 'confirm')];
    }

    private function onConfirm(WhatsAppBotSession $s, Inbound $in): array
    {
        $t = $in->normalized();
        $lang = Script::language($s);
        $options = (array) ($this->script->copy($lang, 'steps')['confirm']['options'] ?? []);
        if ($in->replyId === 'confirm:send' || ($in->replyId === null && ($this->said($t, 'yes', exact: true) || $t === Inbound::normalize((string) ($options['send'] ?? ''))))) {
            return $this->submit($s);
        }
        if ($in->replyId === 'confirm:change' || ($in->replyId === null && ($this->said($t, 'change', exact: true) || $t === Inbound::normalize((string) ($options['change'] ?? ''))))) {
            $s->retries = 0;
            $s->step = 'change';

            return [$this->ask($s, 'change')];
        }

        return $this->retry($s);
    }

    private function onChange(WhatsAppBotSession $s, Inbound $in): array
    {
        $fields = [];
        foreach ($this->script->summary($s, Script::language($s)) as [$field, $label]) {
            $fields[$field] = $label;
        }
        $field = null;
        if ($in->replyId !== null && str_starts_with($in->replyId, 'change:')) {
            $field = substr($in->replyId, 7);
        } elseif ($in->replyId === null) {
            $field = $this->matchTitle($in->normalized(), ['x' => $fields]);
        }
        if (! isset($fields[$field])) {
            return $this->retry($s);
        }
        $s->retries = 0;
        if ($field === 'service') {
            $this->restart($s);

            return [$this->ask($s, 'menu')];
        }
        $s->meta = [...($s->meta ?? []), 'editing' => true];
        $s->step = $field;

        return [$this->ask($s, $field)];
    }

    private function submit(WhatsAppBotSession $s): array
    {
        $lang = Script::language($s);
        $quote = $this->leads->submit($s);
        $s->quote_request_id = $quote->id;
        $s->step = 'done';
        $this->end($s, 'submitted', 'request_sent');
        $name = Script::firstName($s->answer('name')) ?? Script::firstName($s->contact_name);
        $text = $this->script->say($lang, 'thanks', [
            'reply_time' => $this->script->replyTime($lang),
            'work' => (string) config('whatsapp_assistant.work_url'),
        ]);

        return [$this->out('thanks', $this->script->text(self::fill($text, $name), preview: true))];
    }

    // Moving between steps ---------------------------------------------------

    /** Sets the service and its first question. @return string the service's short pitch */
    private function choose(WhatsAppBotSession $s, string $service): string
    {
        $keep = array_intersect_key($s->answers ?? [], ['name' => true]);
        $s->answers = [...$keep, 'service' => $service];
        $s->step = (string) (config("whatsapp_assistant.services.$service")[0] ?? 'name');
        $s->retries = 0;
        $s->score = null;

        return (string) ($this->script->copy(Script::language($s), 'pitch')[$service] ?? '');
    }

    private function advance(WhatsAppBotSession $s): array
    {
        $s->retries = 0;
        if ($this->stopEditing($s)) {
            $s->step = 'confirm';

            return [$this->ask($s, 'confirm')];
        }
        $steps = array_values((array) config('whatsapp_assistant.services.'.$s->answer('service'), []));
        $at = array_search($s->step, $steps, true);
        $next = $at === false ? null : ($steps[$at + 1] ?? null);
        $s->step = $next ?? (filled($s->answer('name')) ? 'confirm' : 'name');

        return [$this->ask($s, $s->step)];
    }

    private function restart(WhatsAppBotSession $s): void
    {
        $s->answers = array_intersect_key($s->answers ?? [], ['name' => true]);
        // The samples this chat already had are remembered, so a new start never resends them.
        $s->meta = array_intersect_key($s->meta ?? [], ['samples_sent' => true, 'sample_groups' => true]);
        $s->step = 'menu';
        $s->retries = 0;
        $s->score = null;
        $s->scan_id = null;
    }

    private function retry(WhatsAppBotSession $s, ?string $message = null): array
    {
        $s->retries++;
        if ($s->retries > (int) config('whatsapp_assistant.max_retries', 2)) {
            return $this->handoff($s, 'stuck');
        }

        return [$this->ask($s, (string) $s->step, $message ?: $this->script->say(Script::language($s), 'retry'), 'retry')];
    }

    private function handoff(WhatsAppBotSession $s, string $reason): array
    {
        $this->end($s, 'human', $reason);
        $this->leads->handoff($s, $reason);

        return [$this->out('handoff', $this->script->text($this->script->say(Script::language($s), $reason === 'media' ? 'media' : 'handoff')))];
    }

    private function end(WhatsAppBotSession $s, string $status, string $reason): void
    {
        $s->status = $status;
        $s->ended_reason = $reason;
        $s->ended_at = now();
    }

    private function stopEditing(WhatsAppBotSession $s): bool
    {
        $meta = $s->meta ?? [];
        $was = (bool) ($meta['editing'] ?? false);
        unset($meta['editing']);
        $s->meta = $meta;

        return $was;
    }

    // Work samples -----------------------------------------------------------

    /** Samples of the kind of design they picked, once per kind in a chat. */
    private function showPick(WhatsAppBotSession $s, string $group): array
    {
        $groups = (array) $s->meta('sample_groups');
        if (in_array($group, $groups, true)) {
            return [];
        }
        $picked = $this->samples->pick($group, $this->sampleIdsSent($s), $this->sampleRoom($s));
        if ($picked->isEmpty()) {
            return [];
        }
        $s->meta = [...($s->meta ?? []), 'sample_groups' => [...$groups, $group]];

        return $this->sampleReplies($s, $picked->all(), withLink: true);
    }

    /**
     * For "can I see your work?": samples of the kind of design they picked,
     * else a mix, skipping any this chat already had. The answer that follows
     * carries the link to the rest.
     */
    private function showWork(WhatsAppBotSession $s): array
    {
        $exclude = $this->sampleIdsSent($s);
        $room = $this->sampleRoom($s);
        $need = $s->answer('service') === 'branding' ? $s->answer('need') : null;
        $picked = is_string($need) ? $this->samples->pick($need, $exclude, $room) : null;
        if ($picked === null || $picked->isEmpty()) {
            $picked = $this->samples->pick(null, $exclude, $room);
        }

        return $this->sampleReplies($s, $picked->all(), withLink: false);
    }

    /**
     * How many samples this chat can still take: never more than the setting,
     * and always leaving room under the chat's message limit for the questions
     * still to come (the next one, name, confirm and thanks).
     */
    private function sampleRoom(WhatsAppBotSession $s): int
    {
        $left = (int) config('whatsapp_assistant.max_messages', 14) - (int) $s->bot_messages - 4;

        return max(0, min((int) config('whatsapp_assistant.samples_per_pick', 3), $left));
    }

    /** @return list<int> */
    private function sampleIdsSent(WhatsAppBotSession $s): array
    {
        return array_values(array_map('intval', (array) $s->meta('samples_sent')));
    }

    /**
     * Each sample as its own photo (or video) message, captioned in the chat's
     * language; the last may say where to see more.
     *
     * @param  list<WorkSample>  $samples
     */
    private function sampleReplies(WhatsAppBotSession $s, array $samples, bool $withLink): array
    {
        $lang = Script::language($s);
        $out = [];
        $sent = $this->sampleIdsSent($s);
        foreach (array_values($samples) as $n => $sample) {
            $caption = $sample->caption($lang);
            if ($withLink && $n === count($samples) - 1) {
                $more = $this->script->say($lang, 'more_work', ['work' => (string) config('whatsapp_assistant.graphics_url')]);
                $caption = filled($caption) ? $caption."\n\n".$more : $more;
            }
            $out[] = $this->out('sample', $this->script->media($sample->kind, $sample->link(), $caption));
            $sent[] = $sample->id;
        }
        if ($out !== []) {
            $s->meta = [...($s->meta ?? []), 'samples_sent' => array_values(array_unique($sent))];
        }

        return $out;
    }

    // The questions ----------------------------------------------------------

    /** The question for a step as a WhatsApp message, with an optional line above it. */
    private function ask(WhatsAppBotSession $s, string $step, ?string $prefix = null, string $kind = 'question'): array
    {
        $lang = Script::language($s);
        $with = fn (string $body) => filled($prefix) ? $prefix."\n\n".$body : $body;
        $steps = (array) $this->script->copy($lang, 'steps');

        if ($step === 'menu') {
            $rows = [];
            foreach (array_keys((array) config('whatsapp_assistant.services')) as $service) {
                $rows['svc:'.$service] = (array) ($this->script->copy($lang, 'services')[$service] ?? [$service]);
            }
            $other = $lang === 'en' ? 'sw' : 'en';

            return $this->out($kind, $this->script->list($lang, $with($this->script->say($lang, 'menu_body')), $this->script->say($lang, 'menu_button'), [
                $this->script->say($lang, 'menu_section') => $rows,
                $this->script->say($lang, 'menu_more') => [
                    'human' => (array) $this->script->copy($lang, 'human_row'),
                    'lang:'.$other => (array) $this->script->copy($lang, 'language_row'),
                ],
            ]));
        }

        if ($step === 'name') {
            $profile = self::cleanName((string) $s->contact_name);
            if ($profile !== null) {
                return $this->out($kind, $this->script->buttons($lang, $with((string) $steps['name']['body']), ['name:profile' => $profile]));
            }

            return $this->out($kind, $this->script->text($with((string) $steps['name']['body_no_name'])));
        }

        if ($step === 'confirm') {
            $lines = array_map(fn ($row) => '*'.$row[1].':* '.$row[2], $this->script->summary($s, $lang));
            $body = str_replace(':summary', implode("\n", $lines), (string) $steps['confirm']['body']);
            $buttons = [];
            foreach ((array) $steps['confirm']['options'] as $key => $title) {
                $buttons['confirm:'.$key] = (string) $title;
            }

            return $this->out($kind, $this->script->buttons($lang, $with($body), $buttons));
        }

        if ($step === 'change') {
            $rows = [];
            foreach ($this->script->summary($s, $lang) as [$field, $label, $value]) {
                $rows['change:'.$field] = [$label, $value];
            }

            return $this->out($kind, $this->script->list($lang, $with((string) $steps['change']['body']), (string) $steps['change']['button'], [
                (string) $steps['change']['section'] => $rows,
            ]));
        }

        $def = (array) config("whatsapp_assistant.steps.$step", []);
        $copy = (array) ($steps[$step] ?? []);
        $body = $with($this->body($s, $step, $copy));

        return match ($def['type'] ?? 'text') {
            'list' => $this->out($kind, $this->script->list($lang, $body, (string) ($copy['button'] ?? $this->script->say($lang, 'menu_button')), [
                '' => collect((array) ($def['options'] ?? []))->mapWithKeys(fn ($o) => ["opt:$step:$o" => (array) ($copy['options'][$o] ?? [$o])])->all(),
            ])),
            'buttons' => $this->out($kind, $this->script->buttons($lang, $body,
                collect((array) ($def['options'] ?? []))->mapWithKeys(fn ($o) => ["opt:$step:$o" => (string) ($copy['options'][$o] ?? $o)])->all())),
            'url' => $this->out($kind, $this->script->buttons($lang, $body, ["skip:$step" => (string) ($copy['skip'] ?? 'Skip')])),
            default => $this->out($kind, $this->script->text($body)),
        };
    }

    /** A step's question; the SEO goal question also says how the free check went. */
    private function body(WhatsAppBotSession $s, string $step, array $copy): string
    {
        if ($step !== 'seo_goal') {
            return (string) ($copy['body'] ?? '');
        }

        return match ($s->meta('check')) {
            'started' => str_replace(':link', $s->scan_id !== null ? route('scans.show', $s->scan_id) : '', (string) $copy['body']),
            'skipped' => (string) $copy['body_skipped'],
            default => str_replace(':site', (string) ($s->answer('site') ?: ''), (string) $copy['body_no_check']),
        };
    }

    /** @param  array<string, mixed>  $payload */
    private function out(string $kind, array $payload): array
    {
        return ['kind' => $kind, 'payload' => $payload];
    }

    // Reading what they typed ------------------------------------------------

    /**
     * Whether a message is one of a keyword group: a single word when it is the
     * whole message, a phrase anywhere in it (or only as the whole message, exact).
     */
    private function said(string $normalized, string $group, bool $exact = false): bool
    {
        if ($normalized === '') {
            return false;
        }
        foreach ((array) config("whatsapp_assistant.keywords.$group", []) as $word) {
            $word = Inbound::normalize((string) $word);
            if ($normalized === $word) {
                return true;
            }
            if (! $exact && str_contains($word, ' ') && self::hasWords($normalized, $word)) {
                return true;
            }
        }

        return false;
    }

    /**
     * The prepared answer to a question asked in the message, if any.
     *
     * @return array{0: string, 1: string}|null the topic (price, work…) and the answer
     */
    private function faq(string $normalized, string $lang): ?array
    {
        foreach ((array) config('whatsapp_assistant.faq', []) as $topic => $entry) {
            foreach ((array) ($entry['keywords'] ?? []) as $word) {
                if (self::hasWords($normalized, Inbound::normalize((string) $word))) {
                    return [(string) $topic, (string) ($entry[$lang] ?? $entry['en'] ?? '')];
                }
            }
        }

        return null;
    }

    /** A service the message names, first match in config order. */
    private function serviceIn(string $normalized): ?string
    {
        foreach ((array) config('whatsapp_assistant.service_words', []) as $service => $words) {
            foreach ((array) $words as $word) {
                if (self::hasWords($normalized, Inbound::normalize((string) $word))) {
                    return (string) $service;
                }
            }
        }

        return null;
    }

    /**
     * An option whose title (in either language) is the message, or the
     * longest title the message contains: "online shop please" is the shop.
     *
     * @param  array<string, array<string, string>>  $titles  language => [key => title]
     */
    private function matchTitle(string $normalized, array $titles): ?string
    {
        if ($normalized === '') {
            return null;
        }
        $best = null;
        $bestLength = 0;
        foreach ($titles as $byKey) {
            foreach ($byKey as $key => $title) {
                $title = Inbound::normalize((string) $title);
                if ($title === '') {
                    continue;
                }
                if ($normalized === $title) {
                    return (string) $key;
                }
                if (mb_strlen($title) > $bestLength && self::hasWords($normalized, $title)) {
                    $best = (string) $key;
                    $bestLength = mb_strlen($title);
                }
            }
        }

        return $best;
    }

    /** @return array<string, array<string, string>> language => [key => title] */
    private function titles(callable $forLanguage): array
    {
        $out = [];
        foreach (Script::LANGUAGES as $lang) {
            $out[$lang] = $forLanguage($lang);
        }

        return $out;
    }

    /** Whether the words appear in the text as whole words. */
    private static function hasWords(string $text, string $words): bool
    {
        return $words !== '' && preg_match('/(?<![\p{L}\p{N}])'.preg_quote($words, '/').'(?![\p{L}\p{N}])/u', $text) === 1;
    }

    /** The first thing in a message that looks like a website address. */
    public static function addressIn(string $text): ?string
    {
        if (preg_match('~(?:https?://)?(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,24}(?::\d{2,5})?(?:/[^\s]*)?~iu', $text, $m)) {
            return rtrim($m[0], '.,;:!?)');
        }

        return null;
    }

    /**
     * A name as typed: one line, no emoji, links or e-mail addresses, 2 to 80
     * characters with at least two letters. Null when it does not read as one.
     */
    public static function cleanName(string $text): ?string
    {
        $name = trim(preg_replace('/\s+/u', ' ', preg_replace('/[^\p{L}\p{M}\p{N}\s.,&\'()-]+/u', ' ', $text)));
        if (mb_strlen($name) < 2 || mb_strlen($name) > 80 || preg_match_all('/\p{L}/u', $name) < 2) {
            return null;
        }
        if (preg_match('~https?://|www\.|@|\.(com|co|tz|net|org)\b~i', $text)) {
            return null;
        }

        return mb_strtoupper(mb_substr($name, 0, 1)).mb_substr($name, 1);
    }

    /** "Hi :name 👋" with the name, or without it ("Hi 👋") when there is none. */
    private static function fill(string $text, ?string $name): string
    {
        return $name !== null ? str_replace(':name', $name, $text) : preg_replace('/\s?:name/u', '', $text);
    }
}
