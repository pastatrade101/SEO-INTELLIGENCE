<?php

namespace App\Http\Controllers\Api;

use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use App\Mailbox\Push;
use App\Mailbox\PushError;
use App\Models\AppToken;
use App\Models\User;
use App\Services\SupabaseAuth;
use App\Services\SupabaseAuthException;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Str;
use Illuminate\Validation\Rule;

/**
 * The Makutano Sites phone app's way in: the site check (/api/health), its
 * name and logo, sign-in with the portal admin's Supabase account, and the
 * phone's registration for "New email" alerts. The portal offers the app
 * mail only, so a person sees the Mail tab and More.
 */
class SiteAppController extends Controller
{
    private const MAX_ATTEMPTS = 5;

    public function health(): JsonResponse
    {
        return Envelope::ok(['service' => 'seo-check', 'name' => config('mailbox.site_name'), 'mail' => true]);
    }

    public function branding(): JsonResponse
    {
        return Envelope::ok([
            'site_name' => config('mailbox.site_name'),
            'company_name' => config('mailbox.site_name'),
            'logo_url' => url('/brand/email-logo.png'),
            'favicon_url' => url('/apple-touch-icon.png'),
        ]);
    }

    public function login(Request $request, SupabaseAuth $supabase): JsonResponse
    {
        $v = $request->validate([
            'email' => ['required', 'string', 'email', 'max:255'],
            'password' => ['required', 'string', 'max:500'],
            'device_name' => ['nullable', 'string', 'max:100'],
        ]);
        $key = 'app-login:'.Str::lower($v['email']).'|'.$request->ip();
        if (RateLimiter::tooManyAttempts($key, self::MAX_ATTEMPTS)) {
            return Envelope::error(429, 'rate_limited', 'Too many tries. Wait '.RateLimiter::availableIn($key).' seconds and try again.');
        }
        try {
            $account = $supabase->signIn($v['email'], $v['password']);
        } catch (SupabaseAuthException $e) {
            return Envelope::error(503, 'auth_unavailable', $e->getMessage());
        }
        $user = $account === null ? null : User::where('supabase_id', $account['id'])->where('is_admin', true)->first();
        if ($user === null) {
            RateLimiter::hit($key, 60);

            return Envelope::error(401, 'invalid_credentials', 'Wrong email or password.');
        }
        RateLimiter::clear($key);
        $user->forceFill(array_filter(['email' => $account['email'], 'name' => $account['name']]))->save();
        [$row, $token] = AppToken::issue($user, $v['device_name'] ?? null);

        return Envelope::ok(['token' => $token, 'user' => self::user($user, $row), 'expires_at' => $row->expires_at->utc()->format('Y-m-d\TH:i:s\Z')], 'Signed in');
    }

    public function me(Request $request): JsonResponse
    {
        return Envelope::ok(self::user($request->user(), $request->attributes->get('app_token')));
    }

    public function logout(Request $request): JsonResponse
    {
        $request->attributes->get('app_token')?->delete();

        return Envelope::ok(null, 'Signed out');
    }

    public function registerDevice(Request $request, Push $push): JsonResponse
    {
        $v = $request->validate([
            'token' => ['required', 'string', 'max:4096'],
            'platform' => ['required', Rule::in(['android', 'ios'])],
            'device_name' => ['nullable', 'string', 'max:100'],
        ]);
        try {
            $topics = $push->register($request->user(), $v['token'], $v['platform'], $v['device_name'] ?? null);
        } catch (PushError $e) {
            return Envelope::error($e->status, $e->reason, $e->getMessage());
        }

        return Envelope::ok(['topics' => $topics], 'Registered');
    }

    public function removeDevice(Request $request, Push $push): JsonResponse
    {
        $v = $request->validate(['token' => ['required', 'string', 'max:4096']]);
        $push->remove($v['token']);

        return Envelope::ok(null, 'Removed');
    }

    /**
     * The signed-in person as the app reads it: mail, the public page's checks
     * and, once SITE_APP_WHATSAPP is on, the WhatsApp chats and their reply box.
     */
    private static function user(User $user, ?AppToken $token): array
    {
        $permissions = ['mail.view', 'mail.send', 'checks.view'];
        if (config('mailbox.connect.whatsapp')) {
            array_push($permissions, 'ai_conversations.view', 'ai_conversations.handoff');
        }

        return [
            'id' => (string) $user->id,
            'sub' => (string) $user->id,
            'email' => $user->email,
            'name' => $user->name ?: $user->email,
            'role' => 'owner',
            'role_name' => 'Owner',
            'permissions' => $permissions,
            'exp' => $token?->expires_at?->getTimestamp(),
        ];
    }
}
