<?php

namespace App\Models;

use App\Services\AppSettings;
use Illuminate\Database\Eloquent\Concerns\HasUlids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

/**
 * A check started from this app. The SEO engine owns the crawl and the
 * findings; this row links them to the address the person typed.
 *
 * @property string $id
 * @property string $url
 * @property string $host
 * @property int $max_pages
 * @property string $website_id
 * @property string $crawl_id
 * @property string $status
 * @property string|null $verdict
 * @property int|null $pages_checked
 * @property int|null $serious_issues
 * @property string|null $error
 * @property string|null $intent
 * @property Carbon|null $finished_at
 */
class Scan extends Model
{
    use HasUlids;

    protected $fillable = [
        'url', 'host', 'max_pages', 'website_id', 'crawl_id', 'status',
        'verdict', 'pages_checked', 'serious_issues', 'error', 'finished_at', 'intent',
    ];

    protected function casts(): array
    {
        return [
            'max_pages' => 'integer',
            'pages_checked' => 'integer',
            'serious_issues' => 'integer',
            'finished_at' => 'datetime',
        ];
    }

    /** Counts started and failed checks per day for the admin dashboard; they outlive the checks. */
    protected static function booted(): void
    {
        static::created(fn () => DailyCheckCount::bump('started'));
        static::updated(function (Scan $scan) {
            if ($scan->wasChanged('status') && $scan->status === 'failed') {
                DailyCheckCount::bump('failed');
            }
            // The check log keeps how it ended after the check is deleted.
            if ($scan->wasChanged(['status', 'verdict', 'pages_checked', 'serious_issues', 'finished_at'])) {
                CheckLog::query()->where('scan_id', $scan->id)->update($scan->only('status', 'verdict', 'pages_checked', 'serious_issues', 'finished_at'));
            }
        });
    }

    /** When seo:prune deletes this check, or null when it is not finished or nothing is deleted. */
    public function keptUntil(): ?Carbon
    {
        $hours = app(AppSettings::class)->keepHours();

        return $hours > 0 && $this->finished_at ? $this->finished_at->copy()->addHours($hours) : null;
    }

    public function isFinished(): bool
    {
        return $this->status !== 'running';
    }
}
