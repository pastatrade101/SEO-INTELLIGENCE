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
 * morning), set up a weekly test message for a client who agreed, stop one.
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

    /**
     * A weekly test message through one of the site's forms, for a client who
     * agreed in writing. The fields are typed one per line, `name = value`.
     */
    public function storeTest(Request $request, ClientSite $site): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:200'],
            'target' => ['required', 'url:http,https', 'max:2000'],
            'page' => ['nullable', 'url:http,https', 'max:500'],
            'format' => ['required', Rule::in(['json', 'form'])],
            'fields' => ['required', 'string', 'max:20000'],
            'agreed_by' => ['required', 'string', 'max:200'],
            'agreed_on' => ['required', 'date_format:Y-m-d', 'before_or_equal:today'],
            'how' => ['nullable', 'string', 'max:300'],
        ], [
            'target.required' => 'Give the address the form sends to.',
            'agreed_by.required' => 'Say who at the client agreed.',
            'agreed_on.required' => 'Give the day they agreed.',
            'agreed_on.before_or_equal' => 'The day they agreed cannot be in the future.',
        ]);
        foreach (['target', 'page'] as $key) {
            if (filled($data[$key] ?? null) && ! $this->finder->onSite($data[$key], $site)) {
                return back()->withErrors([$key => 'This address must be on '.$site->domain().'.']);
            }
        }
        $fields = self::fieldLines($data['fields']);
        if (is_string($fields)) {
            return back()->withErrors(['fields' => $fields]);
        }
        try {
            $this->engine->addTestMessage($site, ['fields' => $fields] + $data);
            if (! $site->watched()) {
                $this->engine->setWatching($site, false);
            }
        } catch (EngineException $e) {
            return back()->withErrors(['fields' => 'Not saved: '.$e->getMessage()]);
        }
        MaintenanceEngine::forgetBoard();
        $at = MaintenanceEngine::nextTestMessage()->setTimezone(Renewals::tz());

        return back()->with('notice', 'Weekly test message set. The first one goes out on '.$at->format('l j M').' at about '.$at->format('H:i').'.');
    }

    public function destroy(ClientSite $site, string $monitor): RedirectResponse
    {
        try {
            $gone = $this->engine->removeMonitor($site, $monitor);
        } catch (EngineException $e) {
            return back()->withErrors(['forms' => 'Not removed: '.$e->getMessage()]);
        }
        abort_unless($gone !== null, 404);
        MaintenanceEngine::forgetBoard();

        return back()->with('notice', ($gone['kind'] ?? '') === 'submit'
            ? 'Stopped the weekly test message and deleted its history.'
            : 'Stopped watching the form and deleted its check history.');
    }

    /**
     * Reads `name = value` lines; answers the fields, or what is wrong.
     *
     * @return array<string, string>|string
     */
    public static function fieldLines(string $text): array|string
    {
        $fields = [];
        foreach (preg_split('/\r\n|\r|\n/', $text) as $n => $line) {
            if (trim($line) === '') {
                continue;
            }
            if (! str_contains($line, '=')) {
                return 'Line '.($n + 1).' needs a name, an equals sign and a value, like: subject = Hello';
            }
            [$name, $value] = array_map('trim', explode('=', $line, 2));
            if ($name === '' || mb_strlen($name) > 100) {
                return 'Line '.($n + 1).' needs a field name of at most 100 characters.';
            }
            if (mb_strlen($value) > 2000) {
                return 'The value of '.$name.' is longer than 2000 characters.';
            }
            $fields[$name] = $value;
        }
        if ($fields === []) {
            return 'Give at least one field to send.';
        }
        if (count($fields) > 30) {
            return 'At most 30 fields.';
        }

        return $fields;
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
