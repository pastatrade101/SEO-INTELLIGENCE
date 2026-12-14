<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\ClientSite;
use App\Models\Renewal;
use App\Services\Renewals;
use Carbon\CarbonInterface;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Carbon;
use Illuminate\Validation\Rule;
use Inertia\Inertia;
use Inertia\Response;

/**
 * Renewals: every date that keeps a client site online (domain, SSL,
 * hosting, e-mail hosting, the care plan), soonest first, with "renewed"
 * and the dates still missing.
 */
class RenewalController extends Controller
{
    // Kinds typed in on this page. SSL is read from the site, the care plan
    // from the site's "renews on" date; a domain is typed in when the
    // automatic lookup cannot find it (.tz).
    private const ADDABLE = ['domain', 'hosting', 'email_hosting', 'other'];

    public function __construct(private readonly Renewals $renewals) {}

    public function index(Request $request): Response
    {
        $all = $request->query('show') === 'all';
        $today = Renewals::today();
        $rows = Renewal::with('site.client')->get()->map(fn (Renewal $r) => self::row($r, $today));
        $soon = $rows->filter(fn ($r) => $r['days'] !== null && $r['days'] <= 30)->count();
        $sites = ClientSite::with(['client', 'renewals'])->where('status', '!=', 'cancelled')->get()->sortBy(fn ($s) => $s->domain());

        $missing = $sites->map(function (ClientSite $s) {
            $kinds = $s->renewals->keyBy('kind');
            $need = [];
            if (! ($kinds['domain'] ?? null)?->expires_on) {
                $need[] = 'domain';
            }
            if (! isset($kinds['hosting'])) {
                $need[] = 'hosting';
            }

            return $need ? ['id' => $s->id, 'host' => $s->domain(), 'client' => $s->client->name, 'need' => $need] : null;
        })->filter()->values();

        return Inertia::render('Admin/Renewals', [
            'renewals' => $rows
                ->filter(fn ($r) => $all || $r['days'] === null || $r['days'] <= 90)
                ->sortBy(fn ($r) => [$r['days'] === null ? 1 : 0, $r['days'] ?? 0, $r['site']['host']])
                ->values(),
            'show' => $all ? 'all' : 'soon',
            'counts' => ['soon' => $soon, 'total' => $rows->count(), 'later' => $rows->filter(fn ($r) => $r['days'] !== null && $r['days'] > 90)->count()],
            'missing' => $missing,
            'sites' => $sites->map(fn (ClientSite $s) => ['id' => $s->id, 'host' => $s->domain(), 'client' => $s->client->name])->values(),
            'kinds' => collect(self::ADDABLE)->mapWithKeys(fn ($k) => [$k => Renewal::KINDS[$k]]),
            'store' => route('admin.renewals.store'),
            'refresh' => route('admin.renewals.refresh'),
        ]);
    }

    /** @return array<string, mixed> */
    public static function row(Renewal $r, CarbonInterface $today): array
    {
        $standing = Renewals::standing($r, $today);
        $auto = in_array($r->kind, Renewal::AUTO_KINDS, true) && $r->source === 'auto';

        return [
            'id' => $r->id,
            'kind' => $r->kind,
            'kind_label' => $r->kindLabel(),
            'label' => $r->label,
            'provider' => $r->provider,
            'expires_on' => $r->expires_on?->toDateString(),
            'days' => $r->daysLeft($today),
            'tone' => $standing['tone'],
            'standing' => $standing['text'],
            'auto' => $auto,
            'auto_error' => $r->auto_error,
            'checked_at' => $r->checked_at?->toIso8601String(),
            'flags' => $r->flags ?? [],
            'auto_renews' => $r->auto_renews,
            'notes' => $r->notes,
            'renewed_at' => $r->renewed_at?->toIso8601String(),
            'site' => [
                'id' => $r->site->id,
                'host' => $r->site->domain(),
                'client' => $r->site->client->name,
                'link' => route('admin.sites.show', $r->site),
            ],
            'update' => route('admin.renewals.update', $r),
            'renewed' => $r->kind === 'ssl' ? null : route('admin.renewals.renewed', $r),
            'destroy' => in_array($r->kind, Renewal::AUTO_KINDS, true) ? null : route('admin.renewals.destroy', $r),
        ];
    }

    public function store(Request $request): RedirectResponse
    {
        $data = $request->validate([
            'client_site_id' => ['required', 'integer', Rule::exists('client_sites', 'id')],
            'kind' => ['required', Rule::in(self::ADDABLE)],
            'label' => ['nullable', 'string', 'max:160'],
            'provider' => ['nullable', 'string', 'max:160'],
            'expires_on' => ['required', 'date'],
            'auto_renews' => ['boolean'],
            'notes' => ['nullable', 'string', 'max:2000'],
        ]);
        $site = ClientSite::findOrFail($data['client_site_id']);
        // One domain row per site: a typed date goes on the looked-up row.
        $r = $data['kind'] === 'domain' ? $site->renewals()->where('kind', 'domain')->first() : null;
        $r ??= Renewals::make($site, $data['kind']);
        $r->fill([
            'label' => $data['label'] ?? $r->label ?? ($data['kind'] === 'domain' ? $site->domain() : null),
            'provider' => $data['provider'] ?? $r->provider,
            'auto_renews' => (bool) ($data['auto_renews'] ?? false),
            'notes' => $data['notes'] ?? $r->notes,
        ]);
        $r->moveTo(Carbon::parse($data['expires_on']));
        $r->source = 'manual';
        $r->save();

        return back()->with('notice', "{$r->kindLabel()} date saved for {$site->domain()}.");
    }

    public function update(Request $request, Renewal $renewal): RedirectResponse
    {
        $data = $request->validate([
            'label' => ['nullable', 'string', 'max:160'],
            'provider' => ['nullable', 'string', 'max:160'],
            'expires_on' => ['nullable', 'date'],
            'auto_renews' => ['boolean'],
            'notes' => ['nullable', 'string', 'max:2000'],
        ]);
        $this->setDate($renewal, $data['expires_on'] ?? null, typed: array_key_exists('expires_on', $data));
        $renewal->fill(collect($data)->only(['label', 'provider', 'notes'])->all());
        $renewal->auto_renews = (bool) ($data['auto_renews'] ?? $renewal->auto_renews);
        $renewal->save();

        return back()->with('notice', "{$renewal->kindLabel()} for {$renewal->site->domain()} saved.");
    }

    /** Renewed: the new end date; its reminders start again from there. */
    public function renewed(Request $request, Renewal $renewal): RedirectResponse
    {
        abort_if($renewal->kind === 'ssl', 422);
        $data = $request->validate(['expires_on' => ['required', 'date', 'after_or_equal:today']]);
        if ($renewal->kind === 'plan') {
            $this->setDate($renewal, $data['expires_on'], typed: true);
        } else {
            // A renewed domain shows its new date at the registry within a day or so;
            // the typed date stands until the next lookup confirms it.
            $renewal->moveTo(Carbon::parse($data['expires_on']));
            $renewal->source = 'manual';
        }
        $renewal->renewed_at = now();
        $renewal->save();

        return back()->with('notice', "{$renewal->kindLabel()} for {$renewal->site->domain()} renewed until ".Carbon::parse($data['expires_on'])->format('j M Y').'.');
    }

    public function destroy(Renewal $renewal): RedirectResponse
    {
        if (in_array($renewal->kind, Renewal::AUTO_KINDS, true)) {
            return back()->withErrors(['renewal' => 'Domain and certificate dates are looked up for every site and cannot be removed.']);
        }
        $what = "{$renewal->kindLabel()} for {$renewal->site->domain()}";
        if ($renewal->kind === 'plan') {
            $site = $renewal->site;
            $site->renews_on = null;
            $site->save();
            Renewals::syncPlan($site);
        } else {
            $renewal->delete();
        }

        return back()->with('notice', "$what removed.");
    }

    /** Looks up every domain and certificate date now. */
    public function refresh(): RedirectResponse
    {
        $done = $this->renewals->refresh(force: true);
        $errors = $done['errors'] ? ' '.$done['errors'].' could not be checked.' : '';

        return back()->with('notice', 'Looked up '.$done['domain'].' '.($done['domain'] === 1 ? 'domain' : 'domains').' and '.$done['ssl'].' '.($done['ssl'] === 1 ? 'certificate' : 'certificates').'.'.$errors);
    }

    /** A typed date: the care plan's goes on the site; a looked-up date stays as it is. */
    private function setDate(Renewal $r, ?string $date, bool $typed): void
    {
        if (! $typed) {
            return;
        }
        if ($r->kind === 'plan') {
            $site = $r->site;
            $site->renews_on = $date;
            $site->save();
            $r->moveTo($date ? Carbon::parse($date) : null);

            return;
        }
        if ($r->kind === 'ssl' || ($r->kind === 'domain' && $r->source === 'auto' && $r->auto_error === null)) {
            return;
        }
        if ($date) {
            $r->moveTo(Carbon::parse($date));
            $r->source = 'manual';
        }
    }
}
