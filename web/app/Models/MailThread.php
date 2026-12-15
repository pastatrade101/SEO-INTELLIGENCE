<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A conversation. kind "test" holds the weekly SITE MONITOR TEST mail, kept out of the inbox. */
class MailThread extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'participants' => 'array',
            'message_count' => 'integer',
            'unread_count' => 'integer',
            'flagged' => 'boolean',
            'has_attachments' => 'boolean',
            'last_message_at' => 'datetime',
        ];
    }

    public function account(): BelongsTo
    {
        return $this->belongsTo(MailAccount::class, 'mail_account_id');
    }

    public function messages(): HasMany
    {
        return $this->hasMany(MailMessage::class);
    }
}
