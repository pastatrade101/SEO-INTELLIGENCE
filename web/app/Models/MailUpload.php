<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A file attached while writing, kept under storage/app/mail-uploads until sent or cleaned up. */
class MailUpload extends Model
{
    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['size_bytes' => 'integer'];
    }
}
