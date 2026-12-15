<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Concerns\HasUlids;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

/**
 * One check started on the public page, as the owner's phone lists it: the
 * site address, what brings the visitor and how the check ended. Never the
 * report. Kept seo.check_log_months, long after the check itself is deleted.
 *
 * @property string $id
 * @property string|null $scan_id
 * @property string $url
 * @property string $host
 * @property string|null $intent
 * @property int $max_pages
 * @property bool $javascript
 * @property bool $again
 * @property string $status
 * @property string|null $verdict
 * @property int|null $pages_checked
 * @property int|null $serious_issues
 * @property Carbon|null $finished_at
 * @property Carbon|null $created_at
 */
class CheckLog extends Model
{
    use HasUlids;

    protected $table = 'check_log';

    /** What the public form asks ("What brings you here?"), in its order. */
    public const INTENTS = [
        'own_site' => 'Improve my own website',
        'new_site' => 'Planning a new website or a redesign',
        'client_site' => 'Checking a client’s website',
        'competitor' => 'Looking at a competitor',
        'curious' => 'Just curious',
    ];

    protected $fillable = [
        'scan_id', 'url', 'host', 'intent', 'max_pages', 'javascript', 'again',
        'status', 'verdict', 'pages_checked', 'serious_issues', 'finished_at',
    ];

    protected function casts(): array
    {
        return [
            'max_pages' => 'integer',
            'javascript' => 'boolean',
            'again' => 'boolean',
            'pages_checked' => 'integer',
            'serious_issues' => 'integer',
            'finished_at' => 'datetime',
        ];
    }

    public static function intentLabel(?string $intent): ?string
    {
        return $intent !== null ? (self::INTENTS[$intent] ?? null) : null;
    }
}
