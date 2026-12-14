<?php

namespace App\Models;

use Carbon\CarbonInterface;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Carbon;

/**
 * Something of a client site that expires: domain, SSL certificate, hosting,
 * e-mail hosting, the care plan, or anything else typed in.
 *
 * @property int $id
 * @property int $client_site_id
 * @property string $kind
 * @property string|null $label
 * @property string|null $provider
 * @property Carbon|null $expires_on
 * @property string $source auto (looked up) or manual (typed in)
 * @property string|null $auto_error
 * @property Carbon|null $checked_at
 * @property list<string>|null $flags registry statuses worth knowing, e.g. "client hold"
 * @property bool $auto_renews
 * @property list<int> $notify_days
 * @property array{for?: string, steps?: list<int>, flags?: list<string>}|null $notified
 * @property Carbon|null $renewed_at
 * @property string|null $notes
 */
class Renewal extends Model
{
    public const KINDS = [
        'domain' => 'Domain',
        'ssl' => 'SSL certificate',
        'hosting' => 'Hosting',
        'email_hosting' => 'E-mail hosting',
        'plan' => 'Care plan',
        'other' => 'Other',
    ];

    // Days before the date when a reminder goes out. SSL starts late on
    // purpose: Let's Encrypt certificates renew themselves 30 days before
    // they expire, and the ssl monitor already warns at 14 days.
    public const NOTIFY_DAYS = [
        'domain' => [60, 30, 14, 7, 1],
        'ssl' => [7, 3, 1],
        'hosting' => [30, 14, 7, 3, 1],
        'email_hosting' => [30, 14, 7, 3, 1],
        'plan' => [14, 7, 1],
        'other' => [30, 14, 7, 1],
    ];

    // Kinds the app keeps up to date itself; their dates are not typed in.
    public const AUTO_KINDS = ['domain', 'ssl'];

    protected $fillable = ['kind', 'label', 'provider', 'expires_on', 'auto_renews', 'notes'];

    protected $attributes = ['source' => 'manual', 'notify_days' => '[]'];

    protected function casts(): array
    {
        return [
            'expires_on' => 'date',
            'checked_at' => 'datetime',
            'renewed_at' => 'datetime',
            'flags' => 'array',
            'notify_days' => 'array',
            'notified' => 'array',
            'auto_renews' => 'boolean',
        ];
    }

    /** @return BelongsTo<ClientSite, $this> */
    public function site(): BelongsTo
    {
        return $this->belongsTo(ClientSite::class, 'client_site_id');
    }

    public function kindLabel(): string
    {
        return self::KINDS[$this->kind] ?? ucfirst($this->kind);
    }

    /** Whole days from $today to the date: 0 on the day, negative once passed. */
    public function daysLeft(CarbonInterface $today): ?int
    {
        if (! $this->expires_on) {
            return null;
        }

        return (int) $today->copy()->startOfDay()->diffInDays(Carbon::parse($this->expires_on->toDateString(), $today->getTimezone()), false);
    }

    /** Sets a new date; a later date starts a new reminder cycle. */
    public function moveTo(?CarbonInterface $date): void
    {
        $old = $this->expires_on?->toDateString();
        $new = $date?->toDateString();
        if ($old === $new) {
            return;
        }
        $this->expires_on = $new;
        if ($old !== null && $new !== null && $new > $old) {
            $this->renewed_at = now();
        }
    }
}
