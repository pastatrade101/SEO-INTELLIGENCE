<?php

namespace App\Services;

use App\Http\Middleware\HandleInertiaRequests;
use App\Models\QuoteRequest;
use Carbon\CarbonInterface;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;

/**
 * Sends quote requests through Resend's e-mail API (https://resend.com/docs/api-reference/emails/send-email).
 * The owner gets the inquiry with Reply-To set to the person who asked, so
 * answering it is one click. The person gets a confirmation of what they
 * sent. Both are branded HTML (resources/views/emails) with a plain-text part.
 */
class QuoteMailer
{
    private const ENDPOINT = 'https://api.resend.com/emails';

    /** System fonts only: e-mail apps do not load web fonts reliably. */
    private const FONT = '-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica,Arial,sans-serif';

    public function configured(): bool
    {
        return filled(config('services.resend.key'))
            && filled(config('seo.quote.from'))
            && filled(config('seo.contact.email'));
    }

    /**
     * Sends the inquiry and records the outcome on the request.
     *
     * @param  array{verdict?: string, serious_pages?: int, pages_checked?: int, report_url?: string, pdf_url?: string, kept_until?: CarbonInterface}  $context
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
                ...$this->ownerMessage($q, $context),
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
                    ...$this->clientMessage($q, $context),
                ]);
            } catch (\Throwable $e) {
                // The owner already has the inquiry; a missing copy is not worth failing for.
                Log::warning('Quote copy to the requester failed', ['quote' => $q->id, 'error' => $e->getMessage()]);
            }
        }
    }

    /**
     * The inquiry as the owner receives it.
     *
     * @param  array<string, mixed>  $c
     * @return array{subject: string, html: string, text: string}
     */
    public function ownerMessage(QuoteRequest $q, array $c = []): array
    {
        $subject = "New quote request: {$q->host} ({$q->name})";
        $picked = count($q->issues);
        $phoneDigits = preg_replace('/\D+/', '', (string) $q->phone);
        $international = str_starts_with(trim((string) $q->phone), '+') && strlen($phoneDigits) >= 8 && strlen($phoneDigits) <= 15;

        $stats = [];
        if (isset($c['verdict'])) {
            $stats['Result'] = $c['verdict'];
        }
        if (isset($c['serious_pages'], $c['pages_checked'])) {
            $stats['Serious problems'] = "{$c['serious_pages']} of {$c['pages_checked']} ".($c['pages_checked'] === 1 ? 'page' : 'pages');
        }

        $html = view('emails.quote-owner', [
            ...$this->shared($q, $c, $subject),
            'preheader' => "{$q->name} asked for a quote for {$q->host}".($picked ? " ({$picked} ".($picked === 1 ? 'problem' : 'problems').')' : '').'. Reply to answer them directly.',
            'received' => $this->when($q->created_at ?? now()),
            'replyUrl' => 'mailto:'.$q->email.'?subject='.rawurlencode("Your quote for {$q->host}"),
            'whatsappUrl' => $international ? "https://wa.me/{$phoneDigits}" : null,
            'details' => [
                'Website' => $q->host,
                'Name' => $q->name,
                'E-mail' => ['href' => 'mailto:'.$q->email, 'text' => $q->email],
                'Phone / WhatsApp' => $q->phone
                    ? ['href' => 'tel:'.preg_replace('/[^0-9+]/', '', $q->phone), 'text' => $q->phone]
                    : 'Not given',
            ],
            'stats' => $stats,
        ])->render();

        return ['subject' => $subject, 'html' => $html, 'text' => $this->ownerText($q, $c)];
    }

    /**
     * The confirmation the person who asked receives.
     *
     * @param  array<string, mixed>  $c
     * @return array{subject: string, html: string, text: string}
     */
    public function clientMessage(QuoteRequest $q, array $c = []): array
    {
        $subject = "Your quote request for {$q->host}";
        $who = $this->who();
        $replyTime = trim((string) config('seo.quote.reply_time'));
        $whatsapp = HandleInertiaRequests::contact()['whatsapp'];

        $html = view('emails.quote-client', [
            ...$this->shared($q, $c, $subject),
            'preheader' => "{$who} will reply with a free quote for {$q->host}".($replyTime ? " {$replyTime}" : '').'.',
            'who' => $who,
            'replyTime' => $replyTime,
            'steps' => [
                ['Review', "{$who} reads your report and the problems you picked."],
                ['Quote', "You get a quote by e-mail at {$q->email}".($replyTime ? ", {$replyTime}" : '').'.'],
                ['Your decision', 'The quote is free. There is no obligation to go ahead.'],
            ],
            'whatsapp' => $whatsapp ? ['href' => "https://wa.me/{$whatsapp}", 'text' => "+{$whatsapp}"] : null,
        ])->render();

        return ['subject' => $subject, 'html' => $html, 'text' => $this->clientText($q, $c)];
    }

    /**
     * Values both e-mails and their shared layout use. Everything is escaped
     * by the views; nothing typed by a visitor is trusted.
     *
     * @param  array<string, mixed>  $c
     * @return array<string, mixed>
     */
    private function shared(QuoteRequest $q, array $c, string $subject): array
    {
        $brandUrl = (string) (config('seo.report.brand_url') ?: url('/'));
        $accent = (string) config('seo.report.brand_accent');

        return [
            'q' => $q,
            'subject' => $subject,
            'font' => self::FONT,
            'year' => now()->year,
            'siteHost' => (string) parse_url(url('/'), PHP_URL_HOST),
            'firstName' => $this->firstName($q->name),
            'reportUrl' => $c['report_url'] ?? null,
            'pdfUrl' => $c['pdf_url'] ?? null,
            'keptUntil' => isset($c['kept_until']) ? $this->when($c['kept_until']) : null,
            'brand' => [
                'name' => (string) (config('seo.report.brand_name') ?: 'SEO Check'),
                'url' => $brandUrl,
                'url_label' => preg_replace('/^www\./', '', (string) parse_url($brandUrl, PHP_URL_HOST)),
                'accent' => preg_match('/^#[0-9a-f]{6}$/i', $accent) ? $accent : '#f7931a',
                // PNG, not SVG: Gmail and Outlook do not show SVG images.
                'logo' => asset('brand/email-logo.png'),
            ],
        ];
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
            "New quote request from SEO Check: {$q->name} wants help with {$q->host}.",
            '',
            "Website: {$q->host}",
            "Name: {$q->name}",
            "E-mail: {$q->email}",
            'Phone / WhatsApp: '.($q->phone ?: 'not given'),
        ];
        if (isset($c['verdict'])) {
            $lines[] = "Report result: {$c['verdict']}";
        }
        if (isset($c['serious_pages'], $c['pages_checked'])) {
            $lines[] = "Pages with a serious problem: {$c['serious_pages']} of {$c['pages_checked']}";
        }
        $lines[] = '';
        if ($q->issues) {
            $lines[] = 'Problems they want fixed:';
            foreach ($q->issues as $i) {
                $lines[] = "- {$i['title']} ({$i['affected']} ".($i['affected'] === 1 ? 'page' : 'pages').')';
            }
        } else {
            $lines[] = 'They did not pick specific problems; they want a quote for the report as a whole.';
        }
        if ($q->message) {
            $lines[] = '';
            $lines[] = 'Their note:';
            $lines[] = $q->message;
        }
        if (isset($c['report_url'])) {
            $lines[] = '';
            $lines[] = "Report: {$c['report_url']}";
            if (isset($c['kept_until'])) {
                $lines[] = 'The report link works until '.$this->when($c['kept_until']).'. Download the PDF to keep a copy'.(isset($c['pdf_url']) ? ": {$c['pdf_url']}" : '.');
            }
        }
        $lines[] = '';
        $lines[] = 'Reply to this e-mail to answer them directly.';

        return implode("\n", $lines);
    }

    /** @param array<string, mixed> $c */
    private function clientText(QuoteRequest $q, array $c): string
    {
        $who = $this->who();
        $when = trim((string) config('seo.quote.reply_time'));
        $lines = [
            "Hi {$this->firstName($q->name)},",
            '',
            "Thanks for your request. {$who} will look at your report for {$q->host} and reply with a free quote".($when ? " {$when}" : '').'. Your report goes with the request, so there is nothing more to explain.',
            '',
            'What happens next:',
            "1. Review: {$who} reads your report and the problems you picked.",
            "2. Quote: you get a quote by e-mail at {$q->email}.",
            '3. Your decision: the quote is free. There is no obligation to go ahead.',
        ];
        if ($q->issues) {
            $lines[] = '';
            $lines[] = 'You asked about:';
            foreach ($q->issues as $i) {
                $lines[] = "- {$i['title']}";
            }
        }
        if (isset($c['report_url'])) {
            $lines[] = '';
            $lines[] = "Your report: {$c['report_url']}";
            $lines[] = (isset($c['kept_until']) ? 'Kept until '.$this->when($c['kept_until']).', then deleted from our server. ' : '')
                .'Download the PDF to keep a copy'.(isset($c['pdf_url']) ? ": {$c['pdf_url']}" : '.');
        }
        $lines[] = '';
        $lines[] = 'Want to add something? Reply to this e-mail.';
        $lines[] = '';
        $lines[] = 'Kind regards,';
        $lines[] = $who;

        return implode("\n", $lines);
    }

    /** Who replies: the contact name, else the brand on the PDF report. */
    private function who(): string
    {
        return trim((string) config('seo.contact.name')) ?: (string) (config('seo.report.brand_name') ?: 'SEO Check');
    }

    private function firstName(string $name): string
    {
        $first = strtok(trim($name), " \t");

        return $first !== false && $first !== '' ? $first : $name;
    }

    /** "14 Dec 2026, 12:34 EAT" in the report time zone. */
    private function when(CarbonInterface $at): string
    {
        $zone = (string) config('seo.report.timezone');
        if (! in_array($zone, timezone_identifiers_list(), true)) {
            $zone = 'UTC';
        }

        return $at->copy()->setTimezone($zone)->format('j M Y, H:i T');
    }
}
