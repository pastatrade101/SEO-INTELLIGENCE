<?php

namespace App\Services;

use App\Jobs\SendWhatsAppAlert;
use App\Models\CheckLog;
use App\Models\MailAccount;
use App\Models\MailMessage;
use App\Models\QuoteRequest;
use App\Models\Review;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\RateLimiter;
use Throwable;

/**
 * Every portal alert, also by WhatsApp to the owner's number(s): a new SEO
 * check, new email, a quote request (from a report or the WhatsApp assistant)
 * and a client review (docs/whatsapp.md).
 * One queued job per alert per number, sent as the owner's approved template:
 *
 *   Pastatrade101 portal: {{event}}.
 *   {{details}}
 *   Open {{link}} to see it in the portal.
 *
 * Off unless SITE_ALERT_WHATSAPP and SITE_ALERT_WHATSAPP_TEMPLATE are both set.
 * Best effort: a failure is logged and never stops the check, mail, quote or
 * review it is about. Mail alerts carry the sender and subject, never the text.
 */
final class WhatsAppAlerts
{
    public const EVENTS = ['check', 'mail', 'quote', 'review'];

    /** More new emails than this at once become one "N new emails" alert. */
    private const MAX_SINGLE_MAIL = 5;

    private const MAX_NUMBERS = 5;

    private const VARIABLE_MAX = 200;

    public function on(string $event): bool
    {
        return filled(config('mailbox.connect.key'))
            && filled(trim((string) config('mailbox.whatsapp_alerts.template')))
            && self::numbers((string) config('mailbox.whatsapp_alerts.to')) !== []
            && in_array($event, self::events(), true);
    }

    public function check(CheckLog $log): void
    {
        $why = CheckLog::intentLabel($log->intent) ?? ($log->again ? 'Checked again' : 'No reason given');
        if ($log->again && $log->intent !== null) {
            $why = 'Again · '.$why;
        }
        $this->queue('check', (string) $log->id, ['New SEO check: '.$log->host, $why.' · '.$log->url, url('/admin/checks')]);
    }

    /** @param  list<MailMessage>  $messages  new inbox mail, oldest first (no outbound, automatic or monitor mail) */
    public function mail(MailAccount $account, array $messages): void
    {
        if ($messages === []) {
            return;
        }
        if (count($messages) > self::MAX_SINGLE_MAIL) {
            $newest = end($messages);
            $this->queue('mail', 'batch-'.$newest->id, [count($messages).' new emails', 'To '.$account->email_address, url('/admin/mail')]);

            return;
        }
        foreach ($messages as $m) {
            $from = filled($m->from_name) ? $m->from_name : $m->from_address;
            $this->queue('mail', (string) $m->id, [
                'New email from '.$from,
                'Subject: '.(filled($m->subject) ? $m->subject : '(no subject)'),
                url('/admin/mail?thread='.$m->mail_thread_id),
            ]);
        }
    }

    public function quote(QuoteRequest $quote): void
    {
        $this->queue('quote', (string) $quote->id, ['New quote request from '.$quote->name, ($quote->host ?: 'No site').' · '.$quote->email, url('/admin/quotes')]);
    }

    /**
     * A WhatsApp assistant lead, sent as a quote alert: a finished request, a
     * customer asking for a person, or a chat left unfinished.
     */
    public function assistant(string $id, string $title, string $details, string $link): void
    {
        $this->queue('quote', $id, [$title, $details, $link]);
    }

    public function review(Review $review): void
    {
        $about = $review->project ?: ($review->company ?: ($review->client_company ?: mb_substr((string) $review->body, 0, 120)));
        $this->queue('review', (string) $review->id, [
            'New client review from '.$review->name,
            str_repeat('★', max(0, min(5, (int) $review->rating))).' · '.$about,
            url('/admin/reviews'),
        ]);
    }

    /**
     * Tanzanian mobile numbers in the international form Connect needs (it adds
     * no country code): 0752…, 752… and +255 752… all become 255752….
     *
     * @return list<string>
     */
    public static function numbers(string $raw): array
    {
        $out = [];
        foreach (explode(',', $raw) as $part) {
            $d = preg_replace('/\D/', '', $part);
            if (preg_match('/^0([67]\d{8})$/', $d, $m) || preg_match('/^([67]\d{8})$/', $d, $m) || preg_match('/^255([67]\d{8})$/', $d, $m)) {
                $out[] = '255'.$m[1];
            }
        }

        return array_slice(array_values(array_unique($out)), 0, self::MAX_NUMBERS);
    }

    /**
     * A template variable as Meta takes it: one line (no line breaks, tabs or
     * more than four spaces in a row), never empty, at most 200 characters.
     */
    public static function oneLine(string $value): string
    {
        $v = trim(preg_replace('/ {4,}/', '   ', preg_replace('/[\r\n\t]+/', ' ', $value)));
        $v = mb_strlen($v) > self::VARIABLE_MAX ? rtrim(mb_substr($v, 0, self::VARIABLE_MAX - 1)).'…' : $v;

        return $v !== '' ? $v : '—';
    }

    /** @return list<string> */
    private static function events(): array
    {
        return array_values(array_intersect(self::EVENTS, array_map('trim', explode(',', strtolower((string) config('mailbox.whatsapp_alerts.events'))))));
    }

    /** @param  list<string>  $fields  event, details, link */
    private function queue(string $event, string $id, array $fields): void
    {
        if (! $this->on($event)) {
            return;
        }
        try {
            $template = trim((string) config('mailbox.whatsapp_alerts.template'));
            $language = trim((string) config('mailbox.whatsapp_alerts.language')) ?: 'en';
            $fields = array_map([self::class, 'oneLine'], $fields);
            $max = max(1, (int) config('mailbox.whatsapp_alerts.max_per_hour', 20));
            foreach (self::numbers((string) config('mailbox.whatsapp_alerts.to')) as $to) {
                // Every alert spends a message credit, and the public check page can fire often.
                if (RateLimiter::tooManyAttempts('whatsapp-alerts', $max)) {
                    if (Cache::add('whatsapp-alerts:cap-logged', true, max(60, RateLimiter::availableIn('whatsapp-alerts')))) {
                        Log::warning('whatsapp: hourly alert cap reached, alerts skipped until it resets', ['cap' => $max, 'event' => $event]);
                    }

                    return;
                }
                RateLimiter::hit('whatsapp-alerts', 3600);
                SendWhatsAppAlert::dispatch($event, $id, $to, $fields, $template, $language);
            }
        } catch (Throwable $e) {
            Log::warning('whatsapp: the alert could not be queued', ['event' => $event, 'id' => $id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
        }
    }
}
