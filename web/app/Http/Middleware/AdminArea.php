<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * Every /admin response, the sign-in page included: never indexed or cached,
 * and never framed, except a page that allows its own site to frame it
 * (the monthly report preview, shown inside its admin page).
 */
class AdminArea
{
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);
        $response->headers->set('X-Robots-Tag', 'noindex, nofollow');
        $response->headers->set('Cache-Control', 'no-store, private');
        if ($response->headers->get('X-Frame-Options') !== 'SAMEORIGIN') {
            $response->headers->set('X-Frame-Options', 'DENY');
        }

        return $response;
    }
}
