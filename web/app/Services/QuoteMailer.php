<?php

namespace App\Services;

use App\Models\QuoteRequest;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;

/**
 * Sends quote requests through Resend's e-mail API (https://resend.com/docs/api-reference/emails/send-email).
 * The owner gets the inquiry with Reply-To set to the person who asked, so
 * answering it is one click. The person gets a short copy of what they sent.
 */
class QuoteMailer
{
    private const ENDPOINT = 'https://api.resend.com/emails';

    public function configured(): bool
    {
        return filled(config('services.resend.key'))
            && filled(config('seo.quote.from'))
            && filled(config('seo.contact.email'));
    }

    /**
     * Sends the inquiry and records the outcome on the request.
     *
     * @param  array{verdict?: string, serious_pages?: int, pages_checked?: int, report_url?: string}  $context
     */
    public function send(QuoteRequest $q, array $context = []): void
    {
        if (! $this->configured()) {
            $q->update(['delivery' => 'not_configured']);
            Log::warning('Quote request stored but not e-mailed: set RESEND_API_KEY, SEO_QUOTE_FROM and SEO_CONTACT_EMAIL.', ['quote' => $q->id]);

            return;
        }

        try {
            $this->post([
                'from' => config('seo.quote.from'),
                'to' => [config('seo.contact.email')],
                'reply_to' => $q->email,
                'subject' => "Quote request: {$q->host} ({$q->name})",
                'text' => $this->ownerText($q, $context),
                'html' => $this->html($this->ownerText($q, $context)),
            ]);
            $q->update(['delivery' => 'sent', 'delivery_error' => null]);
        } catch (\Throwable $e) {
            $q->update(['delivery' => 'failed', 'delivery_error' => $e->getMessage()]);
            Log::error('Quote request e-mail failed', ['quote' => $q->id, 'error' => $e->getMessage()]);

            return;
        }

        if (config('seo.quote.send_copy')) {
            try {
                $this->post([
                    'from' => config('seo.quote.from'),
                    'to' => [$q->email],
                    'reply_to' => config('seo.contact.email'),
                    'subject' => "We got your request for {$q->host}",
                    'text' => $this->copyText($q),
                    'html' => $this->html($this->copyText($q)),
                ]);
            } catch (\Throwable $e) {
                // The owner already has the inquiry; a missing copy is not worth failing for.
                Log::warning('Quote copy to the requester failed', ['quote' => $q->id, 'error' => $e->getMessage()]);
            }
        }
    }

    /** @param array<string, mixed> $payload */
    private function post(array $payload): void
    {
        $res = Http::withToken((string) config('services.resend.key'))
            ->acceptJson()
            ->timeout(15)
            ->post(self::ENDPOINT, $payload);
        if (! $res->successful()) {
            throw new \RuntimeException('Resend answered '.$res->status().': '.($res->json('message') ?? $res->body()));
        }
    }

    /** @param array<string, mixed> $c */
    private function ownerText(QuoteRequest $q, array $c): string
    {
        $lines = [
            'New quote request from SEO Check',
            '',
            "Website: {$q->host}",
            "Name: {$q->name}",
            "E-mail: {$q->email}",
            'Phone / WhatsApp: '.($q->phone ?: '–'),
        ];
        if (isset($c['verdict'])) {
            $lines[] = "Report result: {$c['verdict']}";
        }
        if (isset($c['serious_pages'], $c['pages_checked'])) {
            $lines[] = "Pages with a serious problem: {$c['serious_pages']} of {$c['pages_checked']}";
        }
        $lines[] = '';
        $lines[] = 'Problems they want fixed:';
        foreach ($q->issues as $i) {
            $lines[] = "- {$i['title']} ({$i['affected']} ".($i['affected'] === 1 ? 'page' : 'pages').')';
        }
        if ($q->message) {
            $lines[] = '';
            $lines[] = 'Their note:';
            $lines[] = $q->message;
        }
        if (isset($c['report_url'])) {
            $lines[] = '';
            $lines[] = "Report: {$c['report_url']}";
        }
        $lines[] = '';
        $lines[] = 'Reply to this e-mail to answer them directly.';

        return implode("\n", $lines);
    }

    private function copyText(QuoteRequest $q): string
    {
        $who = config('seo.contact.name') ?: 'We';
        $when = config('seo.quote.reply_time');
        $lines = [
            "Hi {$q->name},",
            '',
            "Thanks for asking about fixing {$q->host}. {$who} will look at your report and reply with a quote".($when ? " {$when}" : '').'.',
            '',
            'You asked about:',
        ];
        foreach ($q->issues as $i) {
            $lines[] = "- {$i['title']}";
        }
        $lines[] = '';
        $lines[] = 'You can reply to this e-mail if you want to add anything.';

        return implode("\n", $lines);
    }

    /** Plain text as minimal HTML; everything is escaped, nothing is trusted. */
    private function html(string $text): string
    {
        return '<div style="font-family:system-ui,sans-serif;font-size:14px;line-height:1.5;white-space:pre-wrap">'
            .e($text).'</div>';
    }
}
