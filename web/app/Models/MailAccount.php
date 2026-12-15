<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A mailbox the portal reads. `secret` is the sealed password and never leaves the server. */
class MailAccount extends Model
{
    protected $guarded = ['id'];

    protected $hidden = ['secret', 'username', 'imap_host', 'imap_port', 'imap_security', 'smtp_host', 'smtp_port', 'smtp_security'];

    protected function casts(): array
    {
        return [
            'imap_port' => 'integer',
            'smtp_port' => 'integer',
            'sync_days' => 'integer',
            'failures' => 'integer',
            'is_default' => 'boolean',
            'last_error_at' => 'datetime',
            'last_synced_at' => 'datetime',
            'next_sync_at' => 'datetime',
            'sync_lease_until' => 'datetime',
        ];
    }

    public function folders(): HasMany
    {
        return $this->hasMany(MailFolder::class);
    }

    public function threads(): HasMany
    {
        return $this->hasMany(MailThread::class);
    }

    public function messages(): HasMany
    {
        return $this->hasMany(MailMessage::class);
    }

    /** @return array{host: string, port: int, security: string, username: string} */
    public function imapServer(): array
    {
        return ['host' => $this->imap_host, 'port' => $this->imap_port, 'security' => $this->imap_security, 'username' => $this->username];
    }

    public function folder(string $use): ?MailFolder
    {
        return $this->folders->firstWhere('special_use', $use);
    }
}
