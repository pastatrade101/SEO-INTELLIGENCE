<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Carbon;

/**
 * A watched client website. Its monitors and incidents live in the engine's
 * maintenance organization under engine_website_id.
 *
 * @property int $id
 * @property int $client_id
 * @property int|null $plan_id
 * @property string $url
 * @property string $host
 * @property string $engine_website_id
 * @property string $status
 * @property Carbon|null $started_on
 * @property Carbon|null $renews_on
 * @property string|null $fee_override
 * @property string|null $notes
 */
class ClientSite extends Model
{
    public const STATUSES = ['trial', 'active', 'paused', 'cancelled'];

    protected $fillable = ['plan_id', 'status', 'started_on', 'renews_on', 'fee_override', 'notes'];

    protected function casts(): array
    {
        return [
            'started_on' => 'date',
            'renews_on' => 'date',
        ];
    }

    /** @return BelongsTo<Client, $this> */
    public function client(): BelongsTo
    {
        return $this->belongsTo(Client::class);
    }

    /** @return BelongsTo<MaintenancePlan, $this> */
    public function plan(): BelongsTo
    {
        return $this->belongsTo(MaintenancePlan::class, 'plan_id');
    }

    /** Whether its monitors should run (paused and cancelled sites are switched off). */
    public function watched(): bool
    {
        return in_array($this->status, ['trial', 'active'], true);
    }
}
