<?php

namespace App\Http\Middleware;

use App\Http\Api\Envelope;
use App\Models\AppToken;
use Closure;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Symfony\Component\HttpFoundation\Response;

/**
 * The phone app's sign-in: "Authorization: Bearer <token>" only (never a
 * cookie), for a portal admin. Any refusal is a 401, which signs the phone out.
 */
class AppTokenAuth
{
    public function handle(Request $request, Closure $next): Response
    {
        $token = (string) $request->bearerToken();
        $row = $token !== '' ? AppToken::findValid($token) : null;
        if ($row === null || ! $row->user?->is_admin) {
            return Envelope::error(401, 'unauthenticated', 'Sign in again.');
        }
        if ($row->last_used_at === null || $row->last_used_at->lt(now()->subMinutes(5))) {
            $row->forceFill(['last_used_at' => now()])->saveQuietly();
        }
        Auth::setUser($row->user);
        $request->attributes->set('app_token', $row);

        $response = $next($request);
        $response->headers->set('Cache-Control', 'private, no-store');

        return $response;
    }
}
