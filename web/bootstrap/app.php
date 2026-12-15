<?php

use App\Http\Api\Envelope;
use App\Http\Middleware\EnsureAdmin;
use App\Http\Middleware\HandleInertiaRequests;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;
use Illuminate\Http\Request;
use Illuminate\Routing\Middleware\SubstituteBindings;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        // The public check, then the private admin area.
        web: [__DIR__.'/../routes/web.php', __DIR__.'/../routes/admin.php'],
        // The Makutano Sites phone app (mail); the engine keeps /api/v1.
        api: __DIR__.'/../routes/api.php',
        commands: __DIR__.'/../routes/console.php',
        health: '/up',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        // In Docker the app sits behind Caddy on a private network: take the visitor's address
        // (for rate limits) and https from the proxy's headers. Ignored when nothing proxies.
        $middleware->trustProxies(at: ['10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '127.0.0.1']);

        $middleware->web(append: [
            HandleInertiaRequests::class,
        ]);

        // Check admin rights before loading a check from the URL, so nobody
        // else can tell which check ids exist.
        $middleware->prependToPriorityList(before: SubstituteBindings::class, prepend: EnsureAdmin::class);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->shouldRenderJsonWhen(
            fn (Request $request) => $request->is('api/*') || $request->expectsJson(),
        );
        // The phone app's routes answer every error in its envelope, without internals.
        $exceptions->render(fn (Throwable $e, Request $request) => $request->is('api/*') && ! $request->is('api/v1/*')
            ? Envelope::fromException($e)
            : null);
    })->create();
