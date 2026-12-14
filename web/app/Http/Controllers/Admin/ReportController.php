<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\ClientSite;
use App\Models\MonthlyReport;
use App\Services\MaintenanceEngine;
use App\Services\MonitorMailer;
use App\Services\MonthlyReports;
use App\Services\Renewals;
use App\Services\ReportPdf;
use App\Support\MonthlyReportView;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Http\Response as HttpResponse;
use Illuminate\Support\Carbon;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response;

/**
 * Monthly client reports: the list per month, "build a report" for a site
 * and month, and one report with its preview, the admin's notes, the PDF and
 * Send (to the client's report addresses).
 */
class ReportController extends Controller
{
    public function __construct(
        private readonly MonthlyReports $reports,
        private readonly ReportPdf $pdf,
        private readonly MonitorMailer $mail,
    ) {}

    public function index(Request $request): Response
    {
        $months = MonthlyReport::query()->distinct()->orderByDesc('month')->pluck('month');
        $month = $request->query('month');
        $month = is_string($month) && $months->contains($month) ? $month : $months->first();
        if ($month) {
            MonthlyReport::where('month', $month)->where('status', 'building')->get()->each(fn ($r) => $this->reports->advanceOne($r));
        }
        $rows = $month
            ? MonthlyReport::with('site.client')->where('month', $month)->get()
                ->sortBy(fn (MonthlyReport $r) => $r->site->domain())
                ->map(fn (MonthlyReport $r) => self::row($r))->values()
            : collect();

        return Inertia::render('Admin/Reports/Index', [
            'months' => $months->map(fn ($m) => ['value' => $m, 'label' => Carbon::createFromFormat('!Y-m', $m)->format('F Y')]),
            'month' => $month,
            'reports' => $rows,
            'sites' => ClientSite::with('client')->where('status', '!=', 'cancelled')->get()
                ->sortBy(fn ($s) => $s->domain())
                ->map(fn (ClientSite $s) => ['id' => $s->id, 'host' => $s->domain(), 'client' => $s->client->name])->values(),
            'month_options' => self::monthOptions(),
            'store' => route('admin.reports.store'),
            'building' => $rows->contains(fn ($r) => $r['status'] === 'building'),
        ]);
    }

    /** @return array<string, mixed> */
    public static function row(MonthlyReport $r): array
    {
        $m = $r->metrics ?? [];

        return [
            'id' => $r->id,
            'host' => $r->site->domain(),
            'client' => $r->site->client->name,
            'status' => $r->status,
            'uptime' => isset($m['uptime']) ? MonthlyReportView::percent($m['uptime']['percent']) : null,
            'score' => $m['seo']['score'] ?? null,
            'incidents' => isset($m['incidents']) ? count($m['incidents']) : null,
            'partial' => (bool) ($m['period']['partial'] ?? false),
            'sent_at' => $r->sent_at?->toIso8601String(),
            'has_notes' => filled($r->work_notes),
            'link' => route('admin.reports.show', $r),
        ];
    }

    /** This month so far and the three before it. @return list<array{value: string, label: string}> */
    private static function monthOptions(): array
    {
        $now = Renewals::today()->startOfMonth();
        $out = [['value' => $now->format('Y-m'), 'label' => $now->format('F Y').' (so far)']];
        for ($i = 1; $i <= 3; $i++) {
            $m = $now->copy()->subMonths($i);
            $out[] = ['value' => $m->format('Y-m'), 'label' => $m->format('F Y')];
        }

        return $out;
    }

    /** Builds (or rebuilds) a report for one site, or every watched site, and month. */
    public function store(Request $request): RedirectResponse
    {
        $data = $request->validate([
            'site' => ['required', 'string'],
            'month' => ['required', Rule::in(array_column(self::monthOptions(), 'value'))],
        ]);
        $sites = $data['site'] === 'all'
            ? ClientSite::whereIn('status', ['trial', 'active'])->get()
            : ClientSite::whereKey((int) $data['site'])->get();
        if ($sites->isEmpty()) {
            return back()->withErrors(['site' => 'Choose a site.']);
        }
        $built = collect();
        foreach ($sites as $site) {
            $r = MonthlyReport::where('client_site_id', $site->id)->where('month', $data['month'])->first();
            if ($r?->status === 'sent') {
                continue;
            }
            if ($r) {
                $r->created_at = now();
                $this->reports->begin($r);
            } else {
                $r = $this->reports->create($site, $data['month']);
            }
            $built->push($r);
        }
        if ($built->isEmpty()) {
            return back()->withErrors(['report' => 'That report was already sent; open it from the list.']);
        }
        // A crawl from the last few days is reused, so most reports are ready at once.
        $this->reports->advance();

        return $built->count() === 1
            ? redirect()->route('admin.reports.show', $built->first())
            : redirect()->route('admin.reports.index', ['month' => $data['month']])->with('notice', $built->count().' reports started.');
    }

    public function show(MonthlyReport $report): Response
    {
        // An open page finishes its report as soon as the SEO check is analysed.
        $this->reports->advanceOne($report);
        $report->load('site.client');
        $v = MonthlyReportView::of($report);
        $client = $report->site->client;
        $crawl = null;
        if ($report->status === 'building' && $report->crawl_id) {
            try {
                $c = app(MaintenanceEngine::class)->crawl($report->crawl_id);
                $crawl = ['status' => $c['status'], 'pages' => (int) $c['pages_crawled'], 'found' => (int) $c['pages_discovered']];
            } catch (\Throwable) {
            }
        }

        return Inertia::render('Admin/Reports/Show', [
            'report' => [
                'id' => $report->id,
                'month' => $report->month,
                'month_label' => $report->monthLabel(),
                'status' => $report->status,
                'host' => $report->site->domain(),
                'site_link' => route('admin.sites.show', $report->site),
                'client' => $client->name,
                'recipients' => array_values((array) ($client->report_emails ?? [])),
                'clients_link' => route('admin.clients.index'),
                'built_at' => $report->built_at?->toIso8601String(),
                'sent_at' => $report->sent_at?->toIso8601String(),
                'sent_to' => $report->sent_to ?? [],
                'error' => $report->error,
                'work_notes' => $report->work_notes ?? '',
                'next_notes' => $report->next_notes ?? '',
                'summary' => $report->metrics ? $v->summary() : null,
                'tiles' => $report->metrics ? $v->tiles() : [],
                'partial' => (bool) ($report->metrics['period']['partial'] ?? false),
                'crawl' => $crawl,
                'can_send' => $report->status === 'ready' && $this->mail->configured() && filled($client->report_emails),
                'mail_ready' => $this->mail->configured(),
            ],
            'urls' => [
                'index' => route('admin.reports.index', ['month' => $report->month]),
                'preview' => $report->metrics ? route('admin.reports.preview', $report) : null,
                'pdf' => $report->metrics ? route('admin.reports.pdf', $report) : null,
                'update' => route('admin.reports.update', $report),
                'rebuild' => route('admin.reports.rebuild', $report),
                'send' => route('admin.reports.send', $report),
                'destroy' => route('admin.reports.destroy', $report),
            ],
        ]);
    }

    /** The report as a web page, for the preview frame. */
    public function preview(MonthlyReport $report): HttpResponse
    {
        abort_unless($report->metrics, 404);

        return response($this->pdf->html($report))->header('X-Frame-Options', 'SAMEORIGIN');
    }

    public function pdf(Request $request, MonthlyReport $report): HttpResponse
    {
        abort_unless($report->metrics, 404);
        $disposition = $request->boolean('download') ? 'attachment' : 'inline';

        return response($this->pdf->render($report), 200, [
            'Content-Type' => 'application/pdf',
            'Content-Disposition' => $disposition.'; filename="'.ReportPdf::filename($report).'"',
            'Cache-Control' => 'private, no-store',
        ]);
    }

    public function update(Request $request, MonthlyReport $report): RedirectResponse
    {
        if ($report->status === 'sent') {
            return back()->withErrors(['report' => 'This report was already sent, so its notes stay as they were.']);
        }
        $report->fill($request->validate([
            'work_notes' => ['nullable', 'string', 'max:3000'],
            'next_notes' => ['nullable', 'string', 'max:2000'],
        ]))->save();

        return back()->with('notice', 'Notes saved. The preview shows them.');
    }

    /** Freezes the numbers again (after fixing a renewal date or resolving an incident). */
    public function rebuild(MonthlyReport $report): RedirectResponse
    {
        if ($report->status === 'sent') {
            return back()->withErrors(['report' => 'A sent report keeps the numbers it was sent with.']);
        }
        $report->created_at = now();
        $this->reports->begin($report);
        $this->reports->advance();

        return back()->with('notice', $report->fresh()->status === 'ready' ? 'Numbers updated.' : 'Updating: the SEO check is running.');
    }

    public function send(MonthlyReport $report): RedirectResponse
    {
        $report->load('site.client');
        $to = array_values(array_filter((array) ($report->site->client->report_emails ?? [])));
        if ($report->status !== 'ready') {
            return back()->withErrors(['report' => 'Only a ready report can be sent.']);
        }
        if (! $to) {
            return back()->withErrors(['report' => "Add report e-mail addresses for {$report->site->client->name} on the Clients page first."]);
        }
        if (! $this->mail->configured()) {
            return back()->withErrors(['report' => 'E-mail is not set up on this server (RESEND_API_KEY and SEO_QUOTE_FROM).']);
        }
        try {
            $this->mail->report($report, $this->pdf->render($report), $to);
        } catch (\Throwable $e) {
            return back()->withErrors(['report' => 'The report was not sent: '.$e->getMessage()]);
        }
        $report->forceFill(['status' => 'sent', 'sent_at' => now(), 'sent_to' => $to])->save();

        return back()->with('notice', 'Sent to '.implode(', ', $to).'.');
    }

    public function destroy(MonthlyReport $report): RedirectResponse
    {
        $month = $report->month;
        $what = $report->site->domain().' · '.$report->monthLabel();
        $report->delete();

        return redirect()->route('admin.reports.index', ['month' => $month])->with('notice', "Report deleted: $what.");
    }
}
