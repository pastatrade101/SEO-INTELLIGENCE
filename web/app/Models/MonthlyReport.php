<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Carbon;

/**
 * A client site's report for one month. Its numbers are frozen in metrics
 * when it is built; the work notes are the admin's own words.
 *
 * @property int $id
 * @property int $client_site_id
 * @property string $month YYYY-MM
 * @property string $status building, ready, sent or failed
 * @property string|null $crawl_id
 * @property array<string, mixed>|null $metrics
 * @property string|null $work_notes
 * @property string|null $next_notes
 * @property string|null $error
 * @property bool $automatic built by the monthly run (not "Build a report")
 * @property Carbon|null $built_at
 * @property Carbon|null $ready_notice_at
 * @property Carbon|null $sent_at
 * @property list<string>|null $sent_to
 */
class MonthlyReport extends Model
{
    public const STATUSES = ['building', 'ready', 'sent', 'failed'];

    protected $fillable = ['work_notes', 'next_notes'];

    protected $attributes = ['status' => 'building'];

    protected function casts(): array
    {
        return [
            'metrics' => 'array',
            'sent_to' => 'array',
            'automatic' => 'boolean',
            'built_at' => 'datetime',
            'ready_notice_at' => 'datetime',
            'sent_at' => 'datetime',
        ];
    }

    /** @return BelongsTo<ClientSite, $this> */
    public function site(): BelongsTo
    {
        return $this->belongsTo(ClientSite::class, 'client_site_id');
    }

    /** "December 2026". */
    public function monthLabel(): string
    {
        return Carbon::createFromFormat('!Y-m', $this->month)->format('F Y');
    }
}
