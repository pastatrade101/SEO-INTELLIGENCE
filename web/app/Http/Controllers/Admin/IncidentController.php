<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\ClientSite;
use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response;

/** Problems the monitors found on client sites: open, acknowledged and resolved. */
class IncidentController extends Controller
{
    public const STATUSES = ['open', 'acknowledged', 'resolved'];

    public function __construct(private MaintenanceEngine $engine) {}

    public function index(Request $request): Response
    {
        $status = $request->validate(['status' => ['nullable', Rule::in(self::STATUSES)]])['status'] ?? null;
        $sites = ClientSite::all()->keyBy('engine_website_id')->all();
        $rows = [];
        $error = null;
        try {
            $statuses = $status ? [$status] : ['open', 'acknowledged', 'resolved'];
            foreach ($statuses as $s) {
                foreach ($this->engine->incidents($s, null, $s === 'resolved' ? 30 : 100) as $i) {
                    $rows[] = self::row($i, $sites);
                }
            }
        } catch (EngineException $e) {
            $error = $e->getMessage();
        }

        return Inertia::render('Admin/Incidents', [
            'incidents' => $rows,
            'status' => $status ?? '',
            'error' => $error,
        ]);
    }

    public function acknowledge(string $incident): RedirectResponse
    {
        try {
            $this->engine->acknowledge($incident);
        } catch (EngineException $e) {
            return back()->withErrors(['site' => 'Not acknowledged: '.$e->getMessage()]);
        }
        MaintenanceEngine::forgetBoard();

        return back()->with('notice', 'Acknowledged. Reminders for it stop.');
    }

    public function resolve(Request $request, string $incident): RedirectResponse
    {
        $note = $request->validate(['note' => ['required', 'string', 'max:500']])['note'];
        try {
            $this->engine->resolveIncident($incident, $note);
        } catch (EngineException $e) {
            return back()->withErrors(['site' => 'Not resolved: '.$e->getMessage()]);
        }
        MaintenanceEngine::forgetBoard();

        return back()->with('notice', 'Marked as resolved.');
    }

    /**
     * @param  array<string, mixed>  $i  An engine incident.
     * @param  array<string, ClientSite>  $sites  By engine website id.
     * @return array<string, mixed>
     */
    public static function row(array $i, array $sites): array
    {
        $site = $sites[$i['website_id'] ?? ''] ?? null;

        return [
            'id' => $i['id'],
            'title' => $i['title'],
            'severity' => $i['severity'],
            'status' => $i['status'],
            'opened_at' => $i['opened_at'],
            'acknowledged_at' => $i['acknowledged_at'] ?? null,
            'resolved_at' => $i['resolved_at'] ?? null,
            'resolution' => $i['resolution'] ?? null,
            'events' => $i['event_count'] ?? 1,
            'site' => $site ? ['host' => $site->host, 'link' => route('admin.sites.show', $site)] : null,
            'acknowledge' => $i['status'] === 'open' ? route('admin.incidents.acknowledge', $i['id']) : null,
            'resolve' => $i['status'] !== 'resolved' ? route('admin.incidents.resolve', $i['id']) : null,
        ];
    }
}
