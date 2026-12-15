<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\BelongsToMany;
use Illuminate\Database\Eloquent\Relations\HasMany;

class MailMessage extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'to_list' => 'array',
            'cc_list' => 'array',
            'bcc_list' => 'array',
            'reply_to_list' => 'array',
            'sent_at' => 'datetime',
            'received_at' => 'datetime',
            'pending_until' => 'datetime',
            'remote_images' => 'integer',
            'size_bytes' => 'integer',
            'seen' => 'boolean',
            'flagged' => 'boolean',
            'answered' => 'boolean',
            'draft' => 'boolean',
            'outbound' => 'boolean',
            'automatic' => 'boolean',
            'monitor_test' => 'boolean',
            'has_attachments' => 'boolean',
        ];
    }

    public function thread(): BelongsTo
    {
        return $this->belongsTo(MailThread::class, 'mail_thread_id');
    }

    public function account(): BelongsTo
    {
        return $this->belongsTo(MailAccount::class, 'mail_account_id');
    }

    public function locations(): HasMany
    {
        return $this->hasMany(MailLocation::class);
    }

    public function folders(): BelongsToMany
    {
        return $this->belongsToMany(MailFolder::class, 'mail_locations')->withPivot('uid');
    }

    public function attachments(): HasMany
    {
        return $this->hasMany(MailAttachment::class)->orderBy('part');
    }

    /** True while a change made here is still being written to the server. */
    public function isPending(): bool
    {
        return $this->pending_until !== null && $this->pending_until->isFuture();
    }
}
