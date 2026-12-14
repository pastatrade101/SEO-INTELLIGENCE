<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Models\User;
use App\Services\SupabaseAuth;
use App\Services\SupabaseAuthException;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\RateLimiter;
use Illuminate\Support\Str;
use Illuminate\Validation\ValidationException;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/**
 * Admin sign-in. The e-mail and password are checked by Supabase Auth; only
 * a Supabase user marked as admin here (`php artisan admin:grant`) gets in.
 */
class SessionController extends Controller
{
    /** Wrong details: five tries per e-mail and address, then a one-minute wait. */
    private const MAX_ATTEMPTS = 5;

    public function create(Request $request, SupabaseAuth $supabase): InertiaResponse|RedirectResponse
    {
        if ($request->user()?->is_admin) {
            return redirect()->route('admin.dashboard');
        }

        return Inertia::render('Admin/Login', ['ready' => $supabase->configured()]);
    }

    public function store(Request $request, SupabaseAuth $supabase): RedirectResponse
    {
        $data = $request->validate([
            'email' => ['required', 'string', 'email', 'max:255'],
            'password' => ['required', 'string', 'max:500'],
        ]);
        $key = 'admin-login:'.Str::lower($data['email']).'|'.$request->ip();
        if (RateLimiter::tooManyAttempts($key, self::MAX_ATTEMPTS)) {
            throw ValidationException::withMessages([
                'email' => 'Too many tries. Wait '.RateLimiter::availableIn($key).' seconds and try again.',
            ]);
        }

        try {
            $account = $supabase->signIn($data['email'], $data['password']);
        } catch (SupabaseAuthException $e) {
            throw ValidationException::withMessages(['email' => $e->getMessage()]);
        }
        $user = $account === null ? null : User::query()
            ->where('supabase_id', $account['id'])
            ->where('is_admin', true)
            ->first();
        if ($user === null) {
            RateLimiter::hit($key, 60);
            throw ValidationException::withMessages(['email' => 'These details do not match an admin account.']);
        }
        RateLimiter::clear($key);

        // Keep the e-mail and name in step with Supabase.
        $user->forceFill(array_filter(['email' => $account['email'], 'name' => $account['name']]))->save();
        Auth::login($user);
        $request->session()->regenerate();

        return redirect()->intended(route('admin.dashboard'));
    }

    public function destroy(Request $request): RedirectResponse
    {
        Auth::logout();
        $request->session()->invalidate();
        $request->session()->regenerateToken();

        return redirect()->route('admin.login');
    }
}
