<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** Where a message sits on the server. uid is null while a move made here waits to be written. */
class MailLocation extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['uid' => 'integer'];
    }

    public function message(): BelongsTo
    {
        return $this->belongsTo(MailMessage::class, 'mail_message_id');
    }

    public function folder(): BelongsTo
    {
        return $this->belongsTo(MailFolder::class, 'mail_folder_id');
    }
}
