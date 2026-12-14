<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\Client;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response;

/** Maintenance clients: contacts and who gets the monthly report. */
class ClientController extends Controller
{
    public function index(): Response
    {
        $clients = Client::withCount('sites')->with('sites:id,client_id,host')->orderBy('name')->get();

        return Inertia::render('Admin/Clients', [
            'clients' => $clients->map(fn (Client $c) => [
                'id' => $c->id,
                'name' => $c->name,
                'contact_name' => $c->contact_name,
                'contact_email' => $c->contact_email,
                'contact_phone' => $c->contact_phone,
                'report_emails' => implode(', ', $c->report_emails ?? []),
                'report_language' => $c->report_language,
                'notes' => $c->notes,
                'sites' => $c->sites->map(fn ($s) => ['host' => $s->host, 'link' => route('admin.sites.show', $s)])->all(),
                'update' => route('admin.clients.update', $c),
            ])->all(),
        ]);
    }

    public function update(Request $request, Client $client): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:160'],
            'contact_name' => ['nullable', 'string', 'max:160'],
            'contact_email' => ['nullable', 'email', 'max:254'],
            'contact_phone' => ['nullable', 'string', 'max:40'],
            'report_emails' => ['nullable', 'string', 'max:1000'],
            'report_language' => ['required', Rule::in(['en', 'sw'])],
            'notes' => ['nullable', 'string', 'max:2000'],
        ]);
        $emails = collect(preg_split('/[\s,;]+/', (string) ($data['report_emails'] ?? ''), -1, PREG_SPLIT_NO_EMPTY))->map(fn ($e) => strtolower($e))->unique()->values();
        $bad = $emails->reject(fn ($e) => filter_var($e, FILTER_VALIDATE_EMAIL));
        if ($bad->isNotEmpty()) {
            return back()->withErrors(['report_emails' => 'Not an e-mail address: '.$bad->implode(', ')]);
        }
        $client->fill(['report_emails' => $emails->all()] + $data)->save();

        return back()->with('notice', "Saved {$client->name}.");
    }
}
