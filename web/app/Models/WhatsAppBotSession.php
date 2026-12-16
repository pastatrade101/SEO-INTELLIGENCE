<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** One customer's run through the WhatsApp assistant (docs/whatsapp-assistant.md). */
class WhatsAppBotSession extends Model
{
    protected $table = 'whatsapp_bot_sessions';

    public const STATUSES = ['active', 'submitted', 'human', 'stopped', 'abandoned'];

    protected $guarded = ['id'];

    protected function casts(): array
    {
        return [
            'answers' => 'array',
            'meta' => 'array',
            'last_inbound_at' => 'datetime',
            'last_bot_at' => 'datetime',
            'reminded_at' => 'datetime',
            'ended_at' => 'datetime',
        ];
    }

    public function scan(): BelongsTo
    {
        return $this->belongsTo(Scan::class);
    }

    public function quoteRequest(): BelongsTo
    {
        return $this->belongsTo(QuoteRequest::class);
    }

    public function messages(): HasMany
    {
        return $this->hasMany(WhatsAppBotMessage::class, 'session_id');
    }

    public function meta(string $key): mixed
    {
        return ($this->meta ?? [])[$key] ?? null;
    }

    public function answer(string $key): mixed
    {
        return ($this->answers ?? [])[$key] ?? null;
    }
}
