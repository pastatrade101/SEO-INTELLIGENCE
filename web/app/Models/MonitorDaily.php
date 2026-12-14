<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * One monitor's checks on one local day, rolled up from the engine.
 *
 * @property int $id
 * @property int $client_site_id
 * @property string $monitor_id
 * @property string $kind
 * @property string $day Y-m-d, kept as text so lookups match on SQLite and PostgreSQL
 * @property int $checks
 * @property int $up
 * @property int $degraded
 * @property int $down
 * @property int $downtime_minutes
 * @property int|null $latency_avg_ms
 * @property int|null $latency_p50_ms
 * @property int|null $latency_p95_ms
 * @property string|null $note Why the day's last failing check failed
 */
class MonitorDaily extends Model
{
    protected $table = 'monitor_daily';

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'checks' => 'integer',
            'up' => 'integer',
            'degraded' => 'integer',
            'down' => 'integer',
            'downtime_minutes' => 'integer',
            'latency_avg_ms' => 'integer',
            'latency_p50_ms' => 'integer',
            'latency_p95_ms' => 'integer',
        ];
    }
}
