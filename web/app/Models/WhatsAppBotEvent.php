<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** An event Makutano Connect delivered to the portal's webhook, kept once and processed in order. */
class WhatsAppBotEvent extends Model
{
    protected $table = 'whatsapp_bot_events';

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return ['data' => 'array', 'occurred_at' => 'datetime', 'processed_at' => 'datetime'];
    }
}
