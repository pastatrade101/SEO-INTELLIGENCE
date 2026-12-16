<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/**
 * Someone asking for the problems in their report to be fixed.
 *
 * @property int $id
 * @property string|null $scan_id
 * @property string $host
 * @property string $name
 * @property string $email
 * @property string|null $phone
 * @property string|null $message
 * @property list<array{rule_id: string, title: string, affected: int}> $issues
 * @property string $delivery
 * @property string|null $delivery_error
 */
class QuoteRequest extends Model
{
    protected $fillable = ['scan_id', 'host', 'name', 'email', 'phone', 'message', 'issues', 'delivery', 'delivery_error', 'source', 'whatsapp_session_id'];

    protected function casts(): array
    {
        return ['issues' => 'array'];
    }

    /** The check the request came from, until seo:prune deletes it. @return BelongsTo<Scan, $this> */
    public function scan(): BelongsTo
    {
        return $this->belongsTo(Scan::class);
    }
}
