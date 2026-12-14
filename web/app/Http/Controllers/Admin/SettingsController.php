<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Services\AppSettings;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/** Settings for the public check, saved in the database (.env is the fallback). */
class SettingsController extends Controller
{
    public function edit(AppSettings $settings): InertiaResponse
    {
        return Inertia::render('Admin/Settings', [
            ...$settings->forForm(),
            'offered' => $settings->pageLimits(),
            'ceilings' => ['page_limit' => AppSettings::PAGE_LIMIT_CEILING, 'keep_hours' => AppSettings::KEEP_HOURS_CEILING],
            'default_pause_message' => AppSettings::DEFAULT_PAUSE_MESSAGE,
        ]);
    }

    public function update(Request $request, AppSettings $settings): RedirectResponse
    {
        $data = $request->validate([
            'max_page_limit' => ['required', 'integer', 'min:10', 'max:'.AppSettings::PAGE_LIMIT_CEILING],
            'default_page_limit' => ['required', 'integer', 'min:10', 'lte:max_page_limit'],
            'keep_hours' => ['required', 'integer', 'min:0', 'max:'.AppSettings::KEEP_HOURS_CEILING],
            'checks_paused' => ['required', 'boolean'],
            'pause_message' => ['nullable', 'string', 'max:300'],
        ], [
            'default_page_limit.lte' => 'The default page limit cannot be bigger than the maximum.',
        ], [
            'max_page_limit' => 'maximum page limit',
            'default_page_limit' => 'default page limit',
            'keep_hours' => 'keep time',
        ]);
        $data['checks_paused'] = (bool) $data['checks_paused'];
        $data['pause_message'] = trim((string) ($data['pause_message'] ?? ''));
        $settings->save($data);

        return back()->with('notice', 'Settings saved.');
    }
}
