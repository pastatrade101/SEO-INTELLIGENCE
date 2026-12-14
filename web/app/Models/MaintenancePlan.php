<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/**
 * A maintenance tier sold to clients (Basic, Standard, Premium Care).
 *
 * @property int $id
 * @property string $code
 * @property string $name
 * @property string|null $monthly_fee
 * @property string $currency
 * @property int $http_interval_seconds
 * @property array<string, mixed>|null $features
 * @property bool $active
 */
class MaintenancePlan extends Model
{
    protected $fillable = ['name', 'monthly_fee', 'currency', 'http_interval_seconds', 'features', 'active'];

    protected function casts(): array
    {
        return [
            'features' => 'array',
            'active' => 'boolean',
            'http_interval_seconds' => 'integer',
        ];
    }

    /** @return HasMany<ClientSite, $this> */
    public function sites(): HasMany
    {
        return $this->hasMany(ClientSite::class, 'plan_id');
    }
}
