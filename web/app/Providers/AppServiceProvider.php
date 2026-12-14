<?php

namespace App\Providers;

use App\Services\AppSettings;
use App\Services\SeoEngine;
use App\Services\SupabaseAuth;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton(SeoEngine::class, fn () => new SeoEngine(config('seo')));
        $this->app->singleton(SupabaseAuth::class, fn () => new SupabaseAuth(config('services.supabase')));
        // Read from the database once per request (and per job).
        $this->app->scoped(AppSettings::class);
    }

    public function boot(): void
    {
        //
    }
}
