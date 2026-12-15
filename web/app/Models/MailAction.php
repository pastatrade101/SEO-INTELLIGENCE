<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** A change made in the portal, waiting to be written to the mail server. */
class MailAction extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['uid' => 'integer', 'attempts' => 'integer'];
    }

    public function folder(): BelongsTo
    {
        return $this->belongsTo(MailFolder::class, 'mail_folder_id');
    }

    public function target(): BelongsTo
    {
        return $this->belongsTo(MailFolder::class, 'target_folder_id');
    }
}
