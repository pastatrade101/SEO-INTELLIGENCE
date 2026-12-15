<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use App\Services\MonitorException;
use App\Services\Renewals;
use App\Support\MonitorBoard;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response;

/** Client sites: the status board, adding a site, one site's monitors and incidents. */
class SiteController extends Controller
{
    public function __construct(private MaintenanceEngine $engine, private Renewals $renewals) {}

    public function index(MonitorBoard $board): Response
    {
        $sites = ClientSite::with(['client', 'plan'])->orderBy('host')->get();
        $built = $board->rows($sites);
        $lights = collect($built['rows'])->countBy('light');

        return Inertia::render('Admin/Sites/Index', [
            'sites' => $built['rows'],
            'error' => $built['error'],
            'offline' => $built['offline'],
            'counts' => [
                'all' => $sites->count(),
                'red' => $lights['red'] ?? 0,
                'amber' => $lights['amber'] ?? 0,
                'green' => $lights['green'] ?? 0,
                'grey' => $lights['grey'] ?? 0,
            ],
            'alerts_to' => $built['alerts_to'],
            'clients' => Client::orderBy('name')->get(['id', 'name']),
            'plans' => self::plans(),
            'intervals' => config('seo.monitor.intervals'),
            'store' => route('admin.sites.store'),
        ]);
    }

    public function store(Request $request): RedirectResponse
    {
        $data = $request->validate([
            'url' => ['required', 'string', 'max:300'],
            'client_id' => ['nullable', 'integer', Rule::exists('clients', 'id')],
            'client_name' => ['required_without:client_id', 'nullable', 'string', 'max:160'],
            'plan_id' => ['nullable', 'integer', Rule::exists('maintenance_plans', 'id')],
            'status' => ['required', Rule::in(ClientSite::STATUSES)],
            'renews_on' => ['nullable', 'date'],
        ], ['client_name.required_without' => 'Pick a client or type a new client name.']);

        try {
            $where = $this->engine->locate($data['url']);
        } catch (MonitorException $e) {
            return back()->withErrors(['url' => $e->getMessage()])->withInput();
        }
        if (ClientSite::where('host', $where['host'])->orWhere('host', $where['domain'])->orWhere('host', 'www.'.$where['domain'])->exists()) {
            return back()->withErrors(['url' => "{$where['domain']} is already on the board."])->withInput();
        }

        $client = isset($data['client_id']) ? Client::findOrFail($data['client_id']) : Client::firstOrCreate(['name' => trim($data['client_name'])]);
        $plan = isset($data['plan_id']) ? MaintenancePlan::find($data['plan_id']) : null;

        try {
            $websiteId = $this->engine->addSite($client, $plan, $where);
        } catch (EngineException $e) {
            return back()->withErrors(['url' => 'The engine could not add the site: '.$e->getMessage()])->withInput();
        }

        $site = new ClientSite([
            'plan_id' => $plan?->id,
            'status' => $data['status'],
            'started_on' => now()->toDateString(),
            'renews_on' => $data['renews_on'] ?? null,
        ]);
        $site->forceFill(['client_id' => $client->id, 'url' => $where['origin'], 'host' => $where['host'], 'engine_website_id' => $websiteId])->save();
        if (! $site->watched()) {
            $this->engine->setWatching($site, false);
        }
        Renewals::syncPlan($site);
        try {
            // The domain's expiry date now; the certificate's after its first check.
            $this->renewals->syncDomain($site);
        } catch (\Throwable) {
            // monitor:run tries again within the hour.
        }
        MaintenanceEngine::forgetBoard();

        // The site page opens the form finder, to offer the forms it finds.
        return to_route('admin.sites.show', [$site, 'find' => 'forms'])->with('notice', "Watching {$where['host']}. The first checks run within a few minutes.");
    }

    public function show(Request $request, ClientSite $site): Response
    {
        $site->load(['client', 'plan']);
        $monitors = [];
        $incidents = [];
        $error = null;
        try {
            foreach ($this->engine->monitors($site->engine_website_id) as $m) {
                $last = $this->engine->checks($m['id'], 1)[0] ?? null;
                $monitors[] = [
                    'id' => $m['id'],
                    'kind' => $m['kind'],
                    'name' => $m['name'],
                    'target' => $m['target'],
                    'state' => $m['enabled'] ? $m['state'] : 'off',
                    'interval_seconds' => $m['interval_seconds'],
                    'last_checked_at' => $m['last_checked_at'] ?? null,
                    'since' => $m['last_state_change_at'] ?? null,
                    'latency_ms' => $last['latency_ms'] ?? null,
                    'error' => $last && $last['outcome'] !== 'up' ? ($last['error'] ?? null) : null,
                    'days_remaining' => $last['details']['days_remaining'] ?? null,
                    'form' => $m['kind'] === 'form' ? [
                        'fields' => array_values((array) ($m['config']['fields'] ?? [])),
                        'script' => $m['config']['script'] ?? null,
                        'skip_action' => (bool) ($m['config']['skip_action'] ?? false),
                        'failing_days' => (int) ($m['consecutive_failures'] ?? 0),
                        'threshold' => (int) ($m['failure_threshold'] ?? 2),
                        'destroy' => route('admin.sites.forms.destroy', [$site, $m['id']]),
                    ] : null,
                    'test' => $m['kind'] === 'submit' ? [
                        'page' => $m['config']['page'] ?? null,
                        'consent' => (array) ($m['config']['consent'] ?? []),
                        'arrived_after_seconds' => $last['details']['arrived_after_seconds'] ?? null,
                        'reference' => $last['details']['reference'] ?? null,
                        'next_at' => $m['next_check_at'] ?? null,
                        'destroy' => route('admin.sites.forms.destroy', [$site, $m['id']]),
                    ] : null,
                ];
            }
            $incidents = array_map(fn ($i) => IncidentController::row($i, [$site->engine_website_id => $site]), $this->engine->incidents(null, $site->engine_website_id, 20));
        } catch (EngineException $e) {
            $error = $e->getMessage();
        }

        return Inertia::render('Admin/Sites/Show', [
            'site' => [
                'id' => $site->id,
                'host' => $site->host,
                'url' => $site->url,
                'client' => ['id' => $site->client->id, 'name' => $site->client->name],
                'plan_id' => $site->plan_id,
                'plan' => $site->plan?->name,
                'status' => $site->status,
                'started_on' => $site->started_on?->toDateString(),
                'renews_on' => $site->renews_on?->toDateString(),
                'notes' => $site->notes,
                'update' => route('admin.sites.update', $site),
                'destroy' => route('admin.sites.destroy', $site),
                'forms_scan' => route('admin.sites.forms.scan', $site),
                'forms_store' => route('admin.sites.forms.store', $site),
                'tests_store' => route('admin.sites.forms.tests.store', $site),
            ],
            'test_defaults' => self::testDefaults($site),
            'find_forms' => $request->query('find') === 'forms' && $site->watched(),
            'monitors' => $monitors,
            'incidents' => $incidents,
            'renewals' => $site->renewals()->with('site.client')->get()
                ->map(fn ($r) => RenewalController::row($r, Renewals::today()))
                ->sortBy(fn ($r) => [$r['days'] === null ? 1 : 0, $r['days'] ?? 0])->values(),
            'reports' => $site->reports()->with('site.client')->orderByDesc('month')->limit(6)->get()
                ->map(fn ($r) => ReportController::row($r) + ['month_label' => $r->monthLabel()]),
            'renewals_link' => route('admin.renewals.index'),
            'error' => $error,
            'plans' => self::plans(),
            'statuses' => ClientSite::STATUSES,
        ]);
    }

    /**
     * What the test-message popup starts with: the usual fields of a contact
     * form, clearly labelled, sent from the monitor inbox.
     *
     * @return array<string, string>
     */
    private static function testDefaults(ClientSite $site): array
    {
        $base = rtrim($site->url, '/');

        return [
            'name' => 'Contact form test message',
            'target' => $base.'/api/contact',
            'page' => $base.'/contact',
            'fields' => implode("\n", [
                'full_name = Site Monitor (test)',
                'email = {mailbox}',
                'subject = SITE MONITOR TEST – please ignore ({ref})',
                'message = This is the automatic weekly test of your website contact form by Pastatrade101. It needs no reply. Reference {ref}.',
                'locale = en',
            ]),
            'agreed_on' => Renewals::today()->toDateString(),
        ];
    }

    public function update(Request $request, ClientSite $site): RedirectResponse
    {
        $data = $request->validate([
            'plan_id' => ['nullable', 'integer', Rule::exists('maintenance_plans', 'id')],
            'status' => ['required', Rule::in(ClientSite::STATUSES)],
            'renews_on' => ['nullable', 'date'],
            'notes' => ['nullable', 'string', 'max:2000'],
        ]);
        $wasWatched = $site->watched();
        $planChanged = (int) $site->plan_id !== (int) ($data['plan_id'] ?? 0);
        $site->fill($data);

        try {
            if ($planChanged) {
                $this->engine->applyPlan($site, MaintenancePlan::find($data['plan_id'] ?? null));
            }
            if ($wasWatched !== $site->watched()) {
                $this->engine->setWatching($site, $site->watched());
            }
        } catch (EngineException $e) {
            return back()->withErrors(['site' => 'Not saved: '.$e->getMessage()]);
        }
        $site->save();
        Renewals::syncPlan($site);
        MaintenanceEngine::forgetBoard();

        return back()->with('notice', 'Saved.');
    }

    public function destroy(ClientSite $site): RedirectResponse
    {
        try {
            $this->engine->removeSite($site);
        } catch (EngineException $e) {
            return back()->withErrors(['site' => $e->getCode() === 409
                ? 'The engine is busy with this site. Try again in a minute.'
                : 'Not removed: '.$e->getMessage()]);
        }
        DB::transaction(fn () => $site->delete());
        MaintenanceEngine::forgetBoard();

        return to_route('admin.sites.index')->with('notice', "Stopped watching {$site->host} and deleted its monitor history.");
    }

    /** @return list<array<string, mixed>> */
    public static function plans(): array
    {
        return MaintenancePlan::where('active', true)->orderBy('sort')->get()
            ->map(fn (MaintenancePlan $p) => ['id' => $p->id, 'name' => $p->name, 'http_interval_seconds' => $p->http_interval_seconds, 'monthly_fee' => $p->monthly_fee, 'currency' => $p->currency])
            ->all();
    }
}
