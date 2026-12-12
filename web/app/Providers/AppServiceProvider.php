<?php

namespace App\Providers;

use App\Services\SeoEngine;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton(SeoEngine::class, fn () => new SeoEngine(config('seo')));
    }

    public function boot(): void
    {
        //
    }
}
