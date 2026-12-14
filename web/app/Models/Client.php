<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/**
 * A maintenance client: the business a watched site belongs to.
 *
 * @property int $id
 * @property string $name
 * @property string|null $contact_name
 * @property string|null $contact_email
 * @property string|null $contact_phone
 * @property list<string>|null $report_emails
 * @property string $report_language
 * @property string|null $notes
 * @property string|null $engine_client_id
 * @property string|null $engine_project_id
 */
class Client extends Model
{
    protected $fillable = ['name', 'contact_name', 'contact_email', 'contact_phone', 'report_emails', 'report_language', 'notes'];

    protected function casts(): array
    {
        return ['report_emails' => 'array'];
    }

    /** @return HasMany<ClientSite, $this> */
    public function sites(): HasMany
    {
        return $this->hasMany(ClientSite::class);
    }
}
