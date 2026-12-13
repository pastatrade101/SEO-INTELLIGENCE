<?php

namespace App\Http\Controllers;

use App\Models\QuoteRequest;
use App\Models\Scan;
use App\Services\QuoteMailer;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;

class QuoteController extends Controller
{
    public function store(Request $request, Scan $scan, QuoteMailer $mailer): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:100'],
            'email' => ['required', 'email', 'max:200'],
            'phone' => ['nullable', 'string', 'max:40', 'regex:/^[0-9+()\s.-]*$/'],
            'message' => ['nullable', 'string', 'max:2000'],
            'issues' => ['array', 'max:30'],
            'issues.*.rule_id' => ['required', 'string', 'max:100'],
            'issues.*.title' => ['required', 'string', 'max:300'],
            'issues.*.affected' => ['required', 'integer', 'min:0'],
            'context' => ['array'],
            'context.verdict' => ['nullable', 'string', 'max:100'],
            'context.serious_pages' => ['nullable', 'integer', 'min:0'],
            'context.pages_checked' => ['nullable', 'integer', 'min:0'],
            // Honeypot: people never see this field, simple bots fill it.
            'company_site' => ['nullable', 'max:0'],
        ], [
            'phone.regex' => 'Use digits only, for example +255 712 345 678.',
            'company_site.max' => 'Something went wrong. Please try again.',
        ]);

        $quote = QuoteRequest::create([
            'scan_id' => $scan->id,
            'host' => $scan->host,
            'name' => $data['name'],
            'email' => $data['email'],
            'phone' => $data['phone'] ?? null,
            'message' => $data['message'] ?? null,
            'issues' => array_map(fn ($i) => [
                'rule_id' => $i['rule_id'],
                'title' => $i['title'],
                'affected' => (int) $i['affected'],
            ], $data['issues'] ?? []),
        ]);

        $mailer->send($quote, array_filter([
            ...($data['context'] ?? []),
            'report_url' => route('scans.results', $scan),
            'pdf_url' => route('scans.download', [$scan, 'pdf']),
            'kept_until' => $scan->keptUntil(),
        ], fn ($v) => $v !== null));

        return back()->with('quote_sent', ['name' => $quote->name, 'email' => $quote->email]);
    }
}
