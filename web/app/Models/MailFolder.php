<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

class MailFolder extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'uidvalidity' => 'integer',
            'last_uid' => 'integer',
            'backfill_done' => 'boolean',
            'synced_at' => 'datetime',
        ];
    }

    public function account(): BelongsTo
    {
        return $this->belongsTo(MailAccount::class, 'mail_account_id');
    }

    public function locations(): HasMany
    {
        return $this->hasMany(MailLocation::class);
    }
}
