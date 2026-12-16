<?php

namespace App\Support;

use App\Models\CheckLog;
use App\Models\QuoteRequest;
use App\Models\Scan;
use Illuminate\Support\Collection;

/** How checks and quote requests are listed in the admin area. */
class AdminRows
{
    /**
     * @param  Collection<int, Scan>  $scans
     * @return list<array<string, mixed>>
     */
    public static function checks(Collection $scans): array
    {
        // How many kept checks share each site's engine data, so deleting the
        // last one can say that the site's data goes too.
        $perSite = Scan::query()
            ->whereIn('website_id', $scans->pluck('website_id')->unique()->all())
            ->selectRaw('website_id, count(*) as checks')
            ->groupBy('website_id')
            ->pluck('checks', 'website_id');

        return $scans->map(fn (Scan $scan) => [
            'id' => $scan->id,
            'host' => $scan->host,
            'url' => $scan->url,
            'intent' => CheckLog::intentLabel($scan->intent),
            'status' => $scan->status,
            'verdict' => $scan->verdict,
            'error' => $scan->error,
            'max_pages' => $scan->max_pages,
            'pages_checked' => $scan->pages_checked,
            'serious_issues' => $scan->serious_issues,
            'started_at' => $scan->created_at?->toIso8601String(),
            'finished_at' => $scan->finished_at?->toIso8601String(),
            'kept_until' => $scan->keptUntil()?->toIso8601String(),
            'site_checks' => (int) ($perSite[$scan->website_id] ?? 1),
            'links' => [
                'report' => route($scan->isFinished() ? 'scans.results' : 'scans.show', $scan),
                'pdf' => $scan->status === 'done' ? route('scans.download', [$scan, 'pdf']) : null,
                'markdown' => $scan->status === 'done' ? route('scans.download', [$scan, 'markdown']) : null,
                'stop' => route('admin.checks.stop', $scan),
                'delete' => route('admin.checks.destroy', $scan),
            ],
        ])->values()->all();
    }

    /** @return array<string, mixed> */
    /** "New website · Online shop" from a WhatsApp request's "Service: …" lines. */
    private static function whatsappSummary(string $message): string
    {
        $values = [];
        foreach (preg_split('/\R/', $message) as $line) {
            [$label, $value] = array_pad(explode(': ', $line, 2), 2, null);
            if ($value !== null && in_array($label, ['Service', 'Type', 'Phones', 'Need', 'Goal', 'Start'], true)) {
                $values[] = $value;
            }
        }

        return implode(' · ', $values) ?: 'WhatsApp request';
    }

    public static function quote(QuoteRequest $quote): array
    {
        $issues = collect($quote->issues ?? []);

        return [
            'id' => $quote->id,
            'created_at' => $quote->created_at?->toIso8601String(),
            'name' => $quote->name,
            'email' => $quote->email,
            'phone' => $quote->phone,
            'host' => $quote->host,
            'message' => $quote->message,
            'issue_count' => $issues->count(),
            'issues' => $issues->pluck('title')->filter()->take(6)->values()->all(),
            'delivery' => $quote->delivery,
            'delivery_error' => $quote->delivery_error,
            'report' => $quote->scan ? route('scans.results', $quote->scan) : null,
            // From the WhatsApp assistant: no e-mail or issues, a chat and the answers instead.
            'source' => $quote->source ?? 'check',
            'summary' => ($quote->source ?? 'check') === 'whatsapp' ? self::whatsappSummary((string) $quote->message) : null,
            'chat' => ($quote->source ?? 'check') === 'whatsapp' && filled($quote->phone) ? 'https://wa.me/'.preg_replace('/\D/', '', (string) $quote->phone) : null,
            'lead' => $quote->whatsapp_session_id !== null ? route('admin.whatsapp.index', ['lead' => $quote->whatsapp_session_id]) : null,
        ];
    }
}
