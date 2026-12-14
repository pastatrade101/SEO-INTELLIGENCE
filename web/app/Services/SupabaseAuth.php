<?php

namespace App\Services;

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\PendingRequest;
use Illuminate\Support\Facades\Http;

/**
 * Checks an admin's e-mail and password with Supabase Auth (GoTrue) on the
 * self-hosted Supabase. The admin area keeps its own Laravel session, so the
 * Supabase session made by the sign-in is closed again straight away.
 */
class SupabaseAuth
{
    /** @param  array{url?: string|null, key?: string|null}  $config */
    public function __construct(private readonly array $config) {}

    public function configured(): bool
    {
        return filled($this->config['url'] ?? null) && filled($this->config['key'] ?? null);
    }

    /**
     * The Supabase user for these details, or null when Supabase refuses them
     * (wrong password, unknown or unconfirmed e-mail).
     *
     * @return array{id: string, email: string, name: string|null}|null
     *
     * @throws SupabaseAuthException
     */
    public function signIn(string $email, string $password): ?array
    {
        if (! $this->configured()) {
            throw new SupabaseAuthException('Admin sign-in is not set up: set SUPABASE_URL and SUPABASE_PUBLISHABLE_KEY in .env.');
        }
        try {
            $res = $this->http()->post('/auth/v1/token?grant_type=password', ['email' => $email, 'password' => $password]);
        } catch (ConnectionException) {
            throw new SupabaseAuthException('Supabase is not reachable right now. Try again in a minute.');
        }
        if (in_array($res->status(), [400, 401, 403, 422], true)) {
            return null;
        }
        if ($res->status() === 429) {
            throw new SupabaseAuthException('Supabase asks to slow down. Wait a minute and try again.');
        }
        if (! $res->successful() || ! is_string($res->json('user.id'))) {
            throw new SupabaseAuthException('Supabase could not check the sign-in ('.$res->status().'). Try again in a minute.');
        }
        $this->signOut((string) $res->json('access_token'));
        $meta = (array) $res->json('user.user_metadata', []);

        return [
            'id' => strtolower((string) $res->json('user.id')),
            'email' => strtolower((string) $res->json('user.email')),
            'name' => $meta['full_name'] ?? $meta['name'] ?? null,
        ];
    }

    /** Ends the Supabase session the sign-in made; the admin uses a Laravel session instead. */
    private function signOut(string $accessToken): void
    {
        if ($accessToken === '') {
            return;
        }
        try {
            $this->http()->withToken($accessToken)->post('/auth/v1/logout?scope=local');
        } catch (ConnectionException) {
            // The Supabase session then simply expires.
        }
    }

    private function http(): PendingRequest
    {
        return Http::baseUrl(rtrim((string) $this->config['url'], '/'))
            ->withHeaders(['apikey' => (string) $this->config['key']])
            ->acceptJson()
            ->timeout(10)
            ->connectTimeout(5);
    }
}
