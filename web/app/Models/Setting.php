<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * One admin setting. Read them through App\Services\AppSettings, which
 * falls back to config/seo.php for a key with no row.
 *
 * @property string $key
 * @property mixed $value
 */
class Setting extends Model
{
    protected $primaryKey = 'key';

    public $incrementing = false;

    protected $keyType = 'string';

    protected $fillable = ['key', 'value'];

    protected function casts(): array
    {
        return ['value' => 'json'];
    }
}
