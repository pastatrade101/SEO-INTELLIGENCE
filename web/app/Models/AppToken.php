<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Support\Str;

/** A phone app sign-in. Only the token's SHA-256 is stored; the token itself is shown once. */
class AppToken extends Model
{
    protected $guarded = ['id'];

    protected $hidden = ['token_hash'];

    protected function casts(): array
    {
        return ['last_used_at' => 'datetime', 'expires_at' => 'datetime'];
    }

    public function user(): BelongsTo
    {
        return $this->belongsTo(User::class);
    }

    /** @return array{0: self, 1: string} the stored row and the token to hand out */
    public static function issue(User $user, ?string $name): array
    {
        $token = 'pt_'.Str::random(48);
        $row = self::create([
            'user_id' => $user->id,
            'token_hash' => hash('sha256', $token),
            'name' => $name !== null ? mb_substr($name, 0, 100) : null,
            'expires_at' => now()->addDays(max(1, (int) config('mailbox.app_token_days'))),
        ]);

        return [$row, $token];
    }

    public static function findValid(string $token): ?self
    {
        if (! str_starts_with($token, 'pt_') || strlen($token) > 100) {
            return null;
        }

        return self::with('user')->where('token_hash', hash('sha256', $token))->where('expires_at', '>', now())->first();
    }
}
