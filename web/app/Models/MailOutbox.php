<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** A draft or a message on its way (mail module step 2). */
class MailOutbox extends Model
{
    protected $table = 'mail_outbox';

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'to_list' => 'array', 'cc_list' => 'array', 'bcc_list' => 'array',
            'upload_ids' => 'array', 'forward_attachment_ids' => 'array',
            'send_after' => 'datetime', 'next_attempt_at' => 'datetime', 'lease_until' => 'datetime', 'sent_at' => 'datetime',
            'draft_retry_at' => 'datetime',
            'attempts' => 'integer', 'copy_attempts' => 'integer', 'maybe_sent' => 'boolean', 'saved_to_sent' => 'boolean', 'draft_dirty' => 'boolean',
        ];
    }

    public function account(): BelongsTo
    {
        return $this->belongsTo(MailAccount::class, 'mail_account_id');
    }

    public function thread(): BelongsTo
    {
        return $this->belongsTo(MailThread::class, 'mail_thread_id');
    }

    public function replyTo(): BelongsTo
    {
        return $this->belongsTo(MailMessage::class, 'reply_to_message_id');
    }
}
