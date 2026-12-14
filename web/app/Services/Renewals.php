<?php

namespace App\Services;

use App\Models\ClientSite;
use App\Models\Renewal;
use Carbon\CarbonInterface;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Log;

/**
 * Keeps renewal dates current and sends the reminders that are due.
 *
 * Dates: SSL from the ssl monitor's last check, domains over RDAP, the care
 * plan from the site's "renews on" date, the rest typed in. Reminders: each
 * step of notify_days (e.g. 30, 14, 7 days before) goes out once per date;
 * a renewal added late gets one reminder, not one per missed step. Everything
 * due on one run goes out in one e-mail to the admin.
 */
class Renewals
{
    public function __construct(
        private readonly MaintenanceEngine $engine,
        private readonly Rdap $rdap,
        private readonly MonitorMailer $mail,
    ) {}

    public static function tz(): string
    {
        return (string) config('seo.monitor.timezone', 'Africa/Dar_es_Salaam');
    }

    /** Midnight today in the monitor's time zone. */
    public static function today(): Carbon
    {
        return now(self::tz())->startOfDay();
    }

    /** A new renewal of $kind for the site, with the kind's reminder steps. */
    public static function make(ClientSite $site, string $kind): Renewal
    {
        $r = new Renewal(['kind' => $kind]);
        $r->client_site_id = $site->id;
        $r->notify_days = Renewal::NOTIFY_DAYS[$kind] ?? Renewal::NOTIFY_DAYS['other'];
        $r->source = in_array($kind, Renewal::AUTO_KINDS, true) ? 'auto' : 'manual';

        return $r;
    }

    /** The care plan's renewal follows the site's "renews on" date. */
    public static function syncPlan(ClientSite $site): void
    {
        $row = $site->renewals()->where('kind', 'plan')->first();
        if (! $site->renews_on) {
            $row?->delete();

            return;
        }
        $row ??= self::make($site, 'plan');
        $row->label = $site->plan?->name ?? 'Care plan';
        $row->moveTo($site->renews_on);
        $row->save();
    }

    /**
     * Refreshes the dates the app looks up itself: SSL every 6 hours (the
     * certificate is checked twice a day), domains once a day; $force
     * looks both up now.
     *
     * @return array{ssl: int, domain: int, errors: int}
     */
    public function refresh(bool $force = false, ?ClientSite $only = null): array
    {
        $done = ['ssl' => 0, 'domain' => 0, 'errors' => 0];
        $sites = $only ? collect([$only]) : ClientSite::where('status', '!=', 'cancelled')->get();
        foreach ($sites as $site) {
            // Sites saved before renewals existed get their plan row here.
            self::syncPlan($site);
            $rows = $site->renewals()->whereIn('kind', Renewal::AUTO_KINDS)->get()->keyBy('kind');
            try {
                if ($force || ! ($rows['ssl'] ?? null)?->checked_at?->gt(now()->subHours(6))) {
                    $this->syncSsl($site);
                    $done['ssl']++;
                }
                if ($force || ! ($rows['domain'] ?? null)?->checked_at?->gt(now()->subHours(20))) {
                    $this->syncDomain($site);
                    $done['domain']++;
                }
            } catch (\Throwable $e) {
                $done['errors']++;
                Log::warning('Renewal dates not refreshed', ['site' => $site->id, 'error' => $e->getMessage()]);
            }
        }

        return $done;
    }

    /** The certificate's end date, read from the ssl monitor's last check. */
    public function syncSsl(ClientSite $site): void
    {
        $ssl = collect($this->engine->monitors($site->engine_website_id))->firstWhere('kind', 'ssl');
        if (! $ssl) {
            return;
        }
        $check = $this->engine->checks((string) $ssl['id'], 1)[0] ?? null;
        if (! $check) {
            // Not checked yet (a new site): the next run looks again.
            return;
        }
        $row = $site->renewals()->where('kind', 'ssl')->first() ?? self::make($site, 'ssl');
        $row->label = $site->host;
        $row->checked_at = now();
        $notAfter = $check['details']['not_after'] ?? null;
        if ($notAfter) {
            $row->moveTo(Carbon::parse($notAfter)->setTimezone(self::tz()));
            $row->source = 'auto';
            $row->auto_error = null;
            if (preg_match('/(?:^|,\s*)O=([^,]+)/', (string) ($check['details']['issuer'] ?? ''), $m)) {
                $row->provider = trim($m[1]);
            }
        } else {
            $row->auto_error = mb_substr((string) ($check['error'] ?? 'The certificate could not be read.'), 0, 300);
        }
        $row->save();
    }

    /** The domain's registration end date over RDAP. A typed date stays when the lookup fails. */
    public function syncDomain(ClientSite $site): void
    {
        $domain = Rdap::registered($site->host);
        $row = $site->renewals()->where('kind', 'domain')->first() ?? self::make($site, 'domain');
        $row->label = $domain;
        $row->checked_at = now();
        try {
            $found = $this->rdap->lookup($domain, self::tz());
            $row->provider = $found['registrar'] ?? $row->provider;
            $row->flags = array_values(array_intersect($found['statuses'], Rdap::ALARMING)) ?: null;
            if ($found['expires_on']) {
                $date = Carbon::parse($found['expires_on'], self::tz());
                // Just marked renewed: the registry can take a few days to show the
                // new date, and the typed one stands until it does.
                $waiting = $row->renewed_at?->gt(now()->subDays(30)) && $row->expires_on && $date->toDateString() < $row->expires_on->toDateString();
                if (! $waiting) {
                    $row->moveTo($date);
                    $row->source = 'auto';
                }
                $row->auto_error = null;
            } else {
                $row->auto_error = 'The registry gave no expiry date. Type it from the registrar.';
            }
        } catch (MonitorException $e) {
            $row->auto_error = $e->getMessage();
            if (! $row->expires_on) {
                $row->source = 'manual';
            }
        }
        $row->save();
    }

    /**
     * Sends the reminders due now, in one e-mail, once the local reminder
     * hour has come. Returns how many renewals it covered.
     */
    public function remind(?CarbonInterface $now = null): int
    {
        $now = ($now ?? now())->copy()->setTimezone(self::tz());
        if ($now->hour < (int) config('seo.monitor.reminder_hour', 8)) {
            return 0;
        }
        $today = $now->copy()->startOfDay();
        $due = [];
        $rows = Renewal::with('site.client')->whereHas('site', fn ($q) => $q->where('status', '!=', 'cancelled'))->get();
        foreach ($rows as $r) {
            if ($d = self::dueFor($r, $today)) {
                $due[] = $d;
            }
        }
        if (! $due) {
            return 0;
        }
        if (! $this->mail->configured()) {
            Log::warning('Renewal reminders are due but e-mail is not set up (RESEND_API_KEY, SEO_QUOTE_FROM, SEO_MONITOR_ALERT_EMAIL).', ['due' => count($due)]);

            return 0;
        }
        usort($due, fn ($a, $b) => ($a['days'] ?? PHP_INT_MAX) <=> ($b['days'] ?? PHP_INT_MAX));
        // Throws when Resend refuses: nothing is marked, so the next run tries again.
        $this->mail->renewals($due, $today);
        foreach ($due as $d) {
            self::markSent($d);
        }

        return count($due);
    }

    /**
     * The reminder a renewal needs today, if any: the steps reached and not
     * sent yet for this date (-1 stands for "expired"), and registry
     * statuses not reported yet.
     *
     * @return array{renewal: Renewal, days: ?int, steps: list<int>, flags: list<string>}|null
     */
    public static function dueFor(Renewal $r, CarbonInterface $today): ?array
    {
        $n = $r->notified ?? [];
        $for = $r->expires_on?->toDateString();
        $sent = ($n['for'] ?? null) === $for ? array_map('intval', $n['steps'] ?? []) : [];
        $days = $r->daysLeft($today);
        $steps = [];
        if ($days !== null) {
            foreach ($r->notify_days as $step) {
                if ($days <= (int) $step && ! in_array((int) $step, $sent, true)) {
                    $steps[] = (int) $step;
                }
            }
            if ($days < 0 && ! in_array(-1, $sent, true)) {
                $steps[] = -1;
            }
        }
        $flags = array_values(array_diff($r->flags ?? [], $n['flags'] ?? []));
        if (! $steps && ! $flags) {
            return null;
        }

        return ['renewal' => $r, 'days' => $days, 'steps' => $steps, 'flags' => $flags];
    }

    /** @param array{renewal: Renewal, steps: list<int>, flags: list<string>} $due */
    public static function markSent(array $due): void
    {
        $r = $due['renewal'];
        $n = $r->notified ?? [];
        $for = $r->expires_on?->toDateString();
        $sent = ($n['for'] ?? null) === $for ? array_map('intval', $n['steps'] ?? []) : [];
        $r->notified = [
            'for' => $for,
            'steps' => array_values(array_unique([...$sent, ...$due['steps']])),
            // Statuses that cleared are forgotten, so they are reported again if they come back.
            'flags' => array_values(array_intersect(array_unique([...($n['flags'] ?? []), ...$due['flags']]), $r->flags ?? [])),
        ];
        $r->save();
    }

    /**
     * How a renewal stands today, for the admin lists.
     *
     * @return array{tone: string, text: string}
     */
    public static function standing(Renewal $r, CarbonInterface $today): array
    {
        $days = $r->daysLeft($today);
        if ($days === null) {
            return ['tone' => 'none', 'text' => $r->auto_error ? 'Date not found' : 'No date yet'];
        }

        return match (true) {
            $days < 0 => ['tone' => 'bad', 'text' => 'Expired '.self::days(-$days).' ago'],
            $days === 0 => ['tone' => 'bad', 'text' => 'Expires today'],
            $days <= 7 => ['tone' => 'bad', 'text' => 'In '.self::days($days)],
            $days <= 30 => ['tone' => 'warn', 'text' => 'In '.self::days($days)],
            default => ['tone' => 'ok', 'text' => 'In '.self::days($days)],
        };
    }

    public static function days(int $n): string
    {
        return $n === 1 ? '1 day' : number_format($n).' days';
    }
}
