<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * Keeps /admin private: a visitor who is not signed in goes to the admin
 * sign-in page; anyone signed in without admin rights gets a plain 404.
 */
class EnsureAdmin
{
    public function handle(Request $request, Closure $next): Response
    {
        $user = $request->user();
        if ($user === null) {
            abort_if($request->expectsJson(), 404);

            return redirect()->guest(route('admin.login'));
        }
        abort_unless($user->is_admin, 404);

        return $next($request);
    }
}
