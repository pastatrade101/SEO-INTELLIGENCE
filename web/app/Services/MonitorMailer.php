<?php

namespace App\Services;

use App\Http\Middleware\HandleInertiaRequests;
use App\Models\MonthlyReport;
use App\Models\Renewal;
use App\Support\MonthlyReportView;
use Carbon\CarbonInterface;
use Illuminate\Support\Carbon;
use Illuminate\Support\Collection;
use Illuminate\Support\Facades\Http;

/**
 * The client site monitor's e-mails, sent through Resend like the quote
 * e-mails: renewal reminders and "reports ready" notices to the admin, and
 * each approved monthly report (PDF attached) to the client.
 */
class MonitorMailer
{
    private const ENDPOINT = 'https://api.resend.com/emails';

    private const FONT = '-apple-system,BlinkMacSystemFont,Segoe UI,Roboto,Helvetica,Arial,sans-serif';

    /** Whether e-mail can go out at all (Resend key and a from address). */
    public function configured(): bool
    {
        return filled(config('services.resend.key')) && filled(config('seo.quote.from'));
    }

    /** Where the admin's notices go: the alert address, else the contact address. */
    public function adminAddress(): ?string
    {
        return trim((string) config('seo.monitor.alert_email')) ?: (trim((string) config('seo.contact.email')) ?: null);
    }

    /**
     * One e-mail with every renewal reminder due now.
     *
     * @param  list<array{renewal: Renewal, days: ?int, steps: list<int>, flags: list<string>}>  $due
     */
    public function renewals(array $due, CarbonInterface $today): void
    {
        $items = array_map(fn ($d) => [
            'site' => $d['renewal']->site->domain(),
            'client' => $d['renewal']->site->client->name,
            'what' => $d['renewal']->kindLabel(),
            'label' => $d['renewal']->label,
            'provider' => $d['renewal']->provider,
            'date' => $d['renewal']->expires_on?->format('j M Y'),
            'when' => match (true) {
                $d['days'] === null => 'No date',
                $d['days'] < 0 => 'Expired '.Renewals::days(-$d['days']).' ago',
                $d['days'] === 0 => 'Expires today',
                default => 'In '.Renewals::days($d['days']),
            },
            'urgent' => $d['days'] !== null && $d['days'] <= 7,
            'flags' => $d['flags'],
        ], $due);
        $first = $items[0];
        $subject = count($items) === 1
            ? "Renewal: {$first['what']} for {$first['site']} ".lcfirst($first['when'])
            : count($items).' renewals need attention: '.$first['site'].' and more';

        $this->post([
            'to' => [$this->adminAddress()],
            'subject' => $subject,
            ...$this->render('emails.renewals', $subject, 'Renewals to look at: '.collect($items)->map(fn ($i) => "{$i['site']} {$i['what']}")->implode(', ').'.', [
                'items' => $items,
                'link' => route('admin.renewals.index'),
            ]),
            'text' => "Renewals that need attention:\n\n".collect($items)->map(fn ($i) => "- {$i['site']} ({$i['client']}): {$i['what']} {$i['label']}, ".($i['date'] ?? 'no date').", {$i['when']}"
                .($i['flags'] ? '. Registry status: '.implode(', ', $i['flags']) : ''))->implode("\n")."\n\nOpen the renewals list: ".route('admin.renewals.index')."\n",
        ]);
    }

    /** @param Collection<int, MonthlyReport> $reports */
    public function reportsReady(string $month, Collection $reports): void
    {
        $label = Carbon::createFromFormat('!Y-m', $month)->format('F Y');
        $ready = $reports->where('status', 'ready');
        $failed = $reports->where('status', 'failed');
        $subject = $ready->count().' monthly '.($ready->count() === 1 ? 'report' : 'reports')." for $label ".($ready->count() === 1 ? 'is' : 'are').' ready to review';
        $rows = $reports->map(fn (MonthlyReport $r) => [
            'site' => $r->site->domain(),
            'status' => $r->status,
            'uptime' => MonthlyReportView::percent($r->metrics['uptime']['percent'] ?? null),
            'score' => $r->metrics['seo']['score'] ?? null,
            'link' => route('admin.reports.show', $r),
        ])->values()->all();

        $this->post([
            'to' => [$this->adminAddress()],
            'subject' => $subject,
            ...$this->render('emails.reports-ready', $subject, 'Add your notes, then approve and send each report to its client.', [
                'label' => $label,
                'rows' => $rows,
                'failed' => $failed->count(),
                'link' => route('admin.reports.index', ['month' => $month]),
            ]),
            'text' => "$subject.\n\n".collect($rows)->map(fn ($r) => "- {$r['site']}: ".($r['status'] === 'failed' ? 'could not be built' : "uptime {$r['uptime']}".($r['score'] !== null ? ", SEO Health {$r['score']}/100" : '')))->implode("\n")
                ."\n\nReview them: ".route('admin.reports.index', ['month' => $month])."\n",
        ]);
    }

    /**
     * The report to the client, PDF attached.
     *
     * @param  list<string>  $to
     */
    public function report(MonthlyReport $r, string $pdf, array $to): void
    {
        $v = MonthlyReportView::of($r);
        $subject = 'Your website report for '.$v->monthLabel().': '.$v->domain();
        $client = $r->site->client;
        $name = trim((string) ($client->contact_name ?: ''));
        $whatsapp = HandleInertiaRequests::contact()['whatsapp'];
        $payload = [
            'to' => $to,
            'subject' => $subject,
            ...$this->render('emails.monthly-report', $subject, $v->summary(), [
                'v' => $v,
                'r' => $r,
                'greeting' => $name !== '' ? 'Hello '.explode(' ', $name)[0].',' : 'Hello,',
                'tiles' => array_slice($v->tiles(), 0, 3),
                'who' => $v->contact()['name'],
                'whatsapp' => $whatsapp ? ['href' => "https://wa.me/{$whatsapp}", 'text' => "+{$whatsapp}"] : null,
            ]),
            'text' => ($name !== '' ? 'Hello '.explode(' ', $name)[0].",\n\n" : "Hello,\n\n")
                .$v->summary()."\n\nYour full report for ".$v->monthLabel()." is attached as a PDF.\n\n"
                .(filled($r->work_notes) ? "Work done this month:\n".$r->work_notes."\n\n" : '')
                ."Questions? Just reply to this e-mail.\n\n".$v->contact()['name']."\n".$v->brand()['url_label']."\n",
            'attachments' => [['filename' => ReportPdf::filename($r), 'content' => base64_encode($pdf)]],
        ];
        if (filled(config('seo.contact.email'))) {
            $payload['reply_to'] = config('seo.contact.email');
        }
        $this->post($payload);
    }

    /**
     * @param  array<string, mixed>  $data
     * @return array{html: string}
     */
    private function render(string $view, string $subject, string $preheader, array $data): array
    {
        $v = new MonthlyReportView(new MonthlyReport, []);
        $brand = $v->brand() + ['logo' => asset('brand/email-logo.png')];

        return ['html' => view($view, $data + [
            'subject' => $subject,
            'preheader' => $preheader,
            'font' => self::FONT,
            'year' => now()->year,
            'brand' => $brand,
            'tag' => 'Website care',
        ])->render()];
    }

    /** @param array<string, mixed> $payload */
    private function post(array $payload): void
    {
        $res = Http::withToken((string) config('services.resend.key'))
            ->acceptJson()
            ->timeout(30)
            ->post(self::ENDPOINT, ['from' => config('seo.quote.from')] + $payload);
        if (! $res->successful()) {
            throw new \RuntimeException('Resend answered '.$res->status().': '.($res->json('message') ?? $res->body()));
        }
    }
}
