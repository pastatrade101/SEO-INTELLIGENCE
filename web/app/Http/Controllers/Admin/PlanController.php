<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\MaintenancePlan;
use App\Services\EngineException;
use App\Services\MaintenanceEngine;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Inertia\Inertia;
use Inertia\Response;

/** Maintenance plans: names, prices and how often the home page is checked. */
class PlanController extends Controller
{
    public const INTERVALS = [60, 120, 300, 600, 900];

    public function index(): Response
    {
        $plans = MaintenancePlan::withCount(['sites' => fn ($q) => $q->whereIn('status', ['trial', 'active'])])->orderBy('sort')->get();

        return Inertia::render('Admin/Plans', [
            'plans' => $plans->map(fn (MaintenancePlan $p) => [
                'id' => $p->id,
                'code' => $p->code,
                'name' => $p->name,
                'monthly_fee' => $p->monthly_fee,
                'currency' => $p->currency,
                'http_interval_seconds' => $p->http_interval_seconds,
                'active' => $p->active,
                'sites' => $p->sites_count,
                'update' => route('admin.plans.update', $p),
            ])->all(),
            'intervals' => self::INTERVALS,
            'monthly_total' => $plans->groupBy('currency')->map(fn ($g) => $g->sum(fn ($p) => (float) $p->monthly_fee * $p->sites_count))->filter()->all(),
        ]);
    }

    public function update(Request $request, MaintenancePlan $plan, MaintenanceEngine $engine): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:80'],
            'monthly_fee' => ['nullable', 'numeric', 'min:0', 'max:9999999999'],
            'currency' => ['required', 'string', 'size:3', 'alpha'],
            'http_interval_seconds' => ['required', 'integer', 'in:'.implode(',', self::INTERVALS)],
            'active' => ['boolean'],
        ]);
        $data['currency'] = strtoupper($data['currency']);
        $intervalChanged = (int) $plan->http_interval_seconds !== (int) $data['http_interval_seconds'];
        $plan->fill($data)->save();

        if ($intervalChanged) {
            try {
                foreach ($plan->sites()->get() as $site) {
                    $engine->applyPlan($site, $plan);
                }
            } catch (EngineException $e) {
                return back()->withErrors(['site' => 'Plan saved, but not every site got the new interval: '.$e->getMessage()]);
            }
            MaintenanceEngine::forgetBoard();
        }

        return back()->with('notice', "Saved {$plan->name}.");
    }
}
