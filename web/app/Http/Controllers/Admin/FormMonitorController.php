<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\ClientSite;
use App\Services\EngineException;
use App\Services\FormFinder;
use App\Services\MaintenanceEngine;
use App\Services\Renewals;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

/**
 * Form checks of a client site: find the forms and booking widgets on its
 * home and contact pages, watch the ones picked (one passive check every
 * morning), stop watching one.
 */
class FormMonitorController extends Controller
{
    public function __construct(private MaintenanceEngine $engine, private FormFinder $finder) {}

    public function scan(ClientSite $site): JsonResponse
    {
        $scan = $this->finder->scan($site);
        try {
            $watched = collect($this->engine->monitors($site->engine_website_id))->where('kind', 'form');
        } catch (EngineException $e) {
            return response()->json(['error' => 'The engine did not answer: '.$e->getMessage()], 502);
        }
        $found = array_map(fn ($f) => $f + ['watched' => $watched->contains(fn ($m) => self::same($m, $f))], $scan['found']);

        return response()->json(['pages' => $scan['pages'], 'found' => $found]);
    }

    public function store(Request $request, ClientSite $site): RedirectResponse
    {
        $data = $request->validate([
            'forms' => ['required', 'array', 'min:1', 'max:10'],
            'forms.*.name' => ['required', 'string', 'max:200'],
            'forms.*.page' => ['required', 'url:http,https', 'max:2000'],
            'forms.*.selector' => ['nullable', 'string', 'max:300'],
            'forms.*.fields' => ['array', 'max:40'],
            'forms.*.fields.*' => ['string', 'max:200'],
            'forms.*.script' => ['nullable', 'string', 'min:3', 'max:500'],
            'forms.*.skip_action' => ['boolean'],
            'forms.*.kind' => ['required', Rule::in(['form', 'widget'])],
        ], ['forms.required' => 'Pick at least one form to watch.']);

        foreach ($data['forms'] as $i => $f) {
            if (! $this->finder->onSite($f['page'], $site)) {
                return back()->withErrors(["forms.$i.page" => 'The page must be on '.$site->domain().'.']);
            }
        }
        $added = 0;
        try {
            $watched = collect($this->engine->monitors($site->engine_website_id))->where('kind', 'form');
            foreach ($data['forms'] as $f) {
                if ($watched->contains(fn ($m) => self::same($m, $f))) {
                    continue;
                }
                $this->engine->addFormMonitor($site, $f);
                $added++;
            }
            if (! $site->watched()) {
                $this->engine->setWatching($site, false);
            }
        } catch (EngineException $e) {
            return back()->withErrors(['forms' => 'Not saved: '.$e->getMessage()]);
        }
        MaintenanceEngine::forgetBoard();
        $at = MaintenanceEngine::nextFormCheck()->setTimezone(Renewals::tz());
        $when = $at->isSameDay(now()->setTimezone(Renewals::tz())) ? 'this morning' : 'every morning';

        return back()->with('notice', $added === 0
            ? 'Those forms are already watched.'
            : ($added === 1 ? 'Watching 1 form.' : "Watching $added forms.")." They are checked $when from {$at->format('H')}:00.");
    }

    public function destroy(ClientSite $site, string $monitor): RedirectResponse
    {
        try {
            $gone = $this->engine->removeMonitor($site, $monitor);
        } catch (EngineException $e) {
            return back()->withErrors(['forms' => 'Not removed: '.$e->getMessage()]);
        }
        abort_unless($gone, 404);
        MaintenanceEngine::forgetBoard();

        return back()->with('notice', 'Stopped watching the form and deleted its check history.');
    }

    /**
     * True when an engine monitor already watches this form.
     *
     * @param  array<string, mixed>  $m
     * @param  array<string, mixed>  $f
     */
    private static function same(array $m, array $f): bool
    {
        $c = (array) ($m['config'] ?? []);
        $norm = fn ($u) => rtrim(strtolower((string) $u), '/');

        return $norm($m['target'] ?? '') === $norm($f['page'] ?? '')
            && ($c['selector'] ?? null) === ($f['selector'] ?? null)
            && ($c['script'] ?? null) === ($f['script'] ?? null)
            && array_values((array) ($c['fields'] ?? [])) === array_values((array) ($f['fields'] ?? []));
    }
}
