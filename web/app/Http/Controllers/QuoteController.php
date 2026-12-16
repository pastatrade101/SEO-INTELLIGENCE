<?php

namespace App\Http\Controllers;

use App\Models\QuoteRequest;
use App\Models\Scan;
use App\Services\QuoteMailer;
use App\Services\WhatsAppAlerts;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\ValidationException;

class QuoteController extends Controller
{
    public function store(Request $request, Scan $scan, QuoteMailer $mailer, WhatsAppAlerts $whatsapp): RedirectResponse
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
            // Honeypot: people never see this field, simple bots fill it with a link.
            'company_site' => ['nullable', 'string', 'max:500'],
        ], [
            'phone.regex' => 'Use digits only, for example +255 712 345 678.',
        ]);

        // Only a link counts as a bot. Browser autofill once put a person's
        // company name in the hidden field and their quote was refused.
        if (preg_match('~https?://|www\.|<a\s~i', (string) ($data['company_site'] ?? ''))) {
            throw ValidationException::withMessages(['company_site' => 'Something went wrong. Please try again.']);
        }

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

        $whatsapp->quote($quote);

        $mailer->send($quote, array_filter([
            ...($data['context'] ?? []),
            'report_url' => route('scans.results', $scan),
            'pdf_url' => route('scans.download', [$scan, 'pdf']),
            'kept_until' => $scan->keptUntil(),
        ], fn ($v) => $v !== null));

        return back()->with('quote_sent', ['name' => $quote->name, 'email' => $quote->email]);
    }
}
