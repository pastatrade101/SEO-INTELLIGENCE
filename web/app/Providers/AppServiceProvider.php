<?php

namespace App\Providers;

use App\Mailbox\Hosts;
use App\Mailbox\Provider\FakeProvider;
use App\Mailbox\Provider\ImapProvider;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Provider\RoutingProvider;
use App\Mailbox\Sealer;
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

        // The mail module: real IMAP servers, or the in-memory dev mailbox on *.fake-mail.test.
        $this->app->bind(Sealer::class, fn () => Sealer::fromConfig());
        $this->app->singleton(MailProvider::class, fn () => new RoutingProvider(
            new ImapProvider(new Hosts),
            new FakeProvider(storage_path('app/fake-mail')),
        ));
    }

    public function boot(): void
    {
        //
    }
}
