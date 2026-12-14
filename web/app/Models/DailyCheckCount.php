<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Facades\DB;

/**
 * Checks started and failed per day, in the report time zone. Checks are
 * deleted after the keep time; these numbers stay for the admin dashboard.
 *
 * @property string $day
 * @property int $started
 * @property int $failed
 */
class DailyCheckCount extends Model
{
    protected $primaryKey = 'day';

    public $incrementing = false;

    protected $keyType = 'string';

    protected $fillable = ['day', 'started', 'failed'];

    protected function casts(): array
    {
        return ['started' => 'integer', 'failed' => 'integer'];
    }

    /** Today's date where the owner is, e.g. 2026-12-14 in Dar es Salaam. */
    public static function today(): string
    {
        return now(config('seo.report.timezone'))->toDateString();
    }

    /** Adds one to today's count of started or failed checks. */
    public static function bump(string $column): void
    {
        if (! in_array($column, ['started', 'failed'], true)) {
            throw new \InvalidArgumentException("Unknown count: $column");
        }
        static::query()->upsert(
            [['day' => self::today(), $column => 1]],
            ['day'],
            [$column => DB::raw("daily_check_counts.$column + 1")],
        );
    }
}
