<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/**
 * A message the WhatsApp assistant sends (its outbox), with the id WhatsApp
 * gave it once sent. Any other message sent in a chat was written by a person.
 */
class WhatsAppBotMessage extends Model
{
    protected $table = 'whatsapp_bot_messages';

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['payload' => 'array', 'sent_at' => 'datetime'];
    }

    public function session(): BelongsTo
    {
        return $this->belongsTo(WhatsAppBotSession::class, 'session_id');
    }
}
