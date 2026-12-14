<?php

namespace Tests\Feature;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Models\Renewal;
use App\Models\User;
use App\Services\Rdap;
use App\Services\Renewals;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Renewals: dates looked up (SSL, domain) or typed in, reminders once per step, the admin page. */
class RenewalsTest extends TestCase
{
    use RefreshDatabase;

    private const ORG = 'engine.test/api/v1/orgs/m-org/';

    private const TZ = 'Africa/Dar_es_Salaam';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.monitor.alert_email' => 'owner@example.com',
            'seo.monitor.timezone' => self::TZ,
            'services.resend.key' => 're_test',
            'seo.quote.from' => 'SEO Check <hello@example.com>',
        ]);
        $this->travelTo(Carbon::parse('2026-12-10 09:00', self::TZ));
    }

    /** @param  array<string, mixed>  $routes */
    private function fake(array $routes = []): void
    {
        Http::preventStrayRequests();
        Http::fake($routes + [
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs' => Http::response([['id' => 'm-org', 'slug' => 'maintenance-clients']]),
            'api.resend.com/*' => Http::response(['id' => 'em_1']),
        ]);
    }

    private function site(string $host = 'example.com', string $status = 'active'): ClientSite
    {
        $client = Client::firstOrCreate(['name' => 'Acme Safaris']);
        $site = new ClientSite(['status' => $status, 'plan_id' => MaintenancePlan::where('code', 'basic')->value('id')]);
        $site->forceFill(['client_id' => $client->id, 'url' => "https://$host", 'host' => $host, 'engine_website_id' => (string) Str::uuid()])->save();

        return $site;
    }

    private function renewal(ClientSite $site, string $kind, string $expires, array $extra = []): Renewal
    {
        $r = Renewals::make($site, $kind);
        $r->forceFill(['expires_on' => $expires] + $extra)->save();

        return $r;
    }

    private function mails(): int
    {
        return Http::recorded(fn (Request $r) => str_contains($r->url(), 'api.resend.com'))->count();
    }

    private function rdapRoutes(string $expires = '2027-06-02T10:00:00Z', array $status = ['client transfer prohibited']): array
    {
        return [
            'data.iana.org/rdap/dns.json' => Http::response(['services' => [[['com', 'net'], ['http://rdap.example/', 'https://rdap.example/']]]]),
            'rdap.example/domain/*' => Http::response([
                'events' => [['eventAction' => 'registration', 'eventDate' => '2020-06-02T10:00:00Z'], ['eventAction' => 'expiration', 'eventDate' => $expires]],
                'entities' => [['roles' => ['registrar'], 'vcardArray' => ['vcard', [['version', [], 'text', '4.0'], ['fn', [], 'text', 'NameCheap, Inc.']]]]],
                'status' => $status,
            ]),
        ];
    }

    public function test_certificate_and_domain_dates_are_looked_up(): void
    {
        $site = $this->site('www.example.com');
        $site->forceFill(['renews_on' => '2027-01-20'])->save();
        $this->fake($this->rdapRoutes() + [
            self::ORG."websites/{$site->engine_website_id}/monitors" => Http::response([['id' => 'mon-ssl', 'kind' => 'ssl', 'name' => 'Certificate']]),
            self::ORG.'monitors/mon-ssl/checks*' => Http::response(['items' => [[
                'outcome' => 'up', 'checked_at' => now()->toIso8601String(),
                'details' => ['not_after' => '2027-02-28T22:30:00Z', 'issuer' => "C=US, O=Let's Encrypt, CN=R11"],
            ]]]),
        ]);

        $done = app(Renewals::class)->refresh(force: true);

        $this->assertSame(['ssl' => 1, 'domain' => 1, 'errors' => 0], $done);
        $ssl = $site->renewals()->where('kind', 'ssl')->sole();
        // 22:30 UTC on the 28th is already 1 March in Dar es Salaam.
        $this->assertSame(['2027-03-01', "Let's Encrypt", 'auto'], [$ssl->expires_on->toDateString(), $ssl->provider, $ssl->source]);
        $domain = $site->renewals()->where('kind', 'domain')->sole();
        $this->assertSame(['example.com', '2027-06-02', 'NameCheap, Inc.', null], [$domain->label, $domain->expires_on->toDateString(), $domain->provider, $domain->flags]);
        Http::assertSent(fn (Request $r) => $r->url() === 'https://rdap.example/domain/example.com');
        // A plan date saved before renewals existed gets its row too.
        $this->assertSame('2027-01-20', $site->renewals()->where('kind', 'plan')->sole()->expires_on->toDateString());

        // Within the hour nothing is looked up again.
        $this->assertSame(['ssl' => 0, 'domain' => 0, 'errors' => 0], app(Renewals::class)->refresh());
    }

    public function test_a_domain_the_registry_cannot_look_up_keeps_its_typed_date(): void
    {
        $this->assertSame('example.co.tz', Rdap::registered('www.shop.example.co.tz'));
        $this->assertSame('example.com', Rdap::registered('blog.example.com'));

        $site = $this->site('example.co.tz');
        $typed = $this->renewal($site, 'domain', '2027-05-01', ['source' => 'manual']);
        $this->fake($this->rdapRoutes());

        app(Renewals::class)->syncDomain($site);

        $typed->refresh();
        $this->assertSame(['2027-05-01', 'manual'], [$typed->expires_on->toDateString(), $typed->source]);
        $this->assertStringContainsString('.tz domains cannot be looked up automatically', $typed->auto_error);
    }

    public function test_a_renewed_domain_keeps_its_new_date_until_the_registry_shows_it(): void
    {
        $site = $this->site();
        $row = $this->renewal($site, 'domain', '2027-06-02', ['source' => 'manual', 'renewed_at' => now()]);
        $row->update(['expires_on' => '2028-06-02']);
        $this->fake($this->rdapRoutes('2027-06-02T10:00:00Z'));

        app(Renewals::class)->syncDomain($site);
        $this->assertSame('2028-06-02', $row->fresh()->expires_on->toDateString());

        $this->travel(31)->days();
        app(Renewals::class)->syncDomain($site);
        $this->assertSame(['2027-06-02', 'auto'], [$row->fresh()->expires_on->toDateString(), $row->fresh()->source]);
    }

    public function test_a_registry_hold_is_reported(): void
    {
        $site = $this->site();
        $this->fake($this->rdapRoutes(status: ['client hold', 'client transfer prohibited']));

        app(Renewals::class)->syncDomain($site);
        $this->assertSame(1, app(Renewals::class)->remind());
        $this->assertSame(0, app(Renewals::class)->remind());
        $this->assertSame(['client hold'], $site->renewals()->where('kind', 'domain')->sole()->flags);
    }

    public function test_each_reminder_step_goes_out_once(): void
    {
        $site = $this->site();
        $hosting = $this->renewal($site, 'hosting', '2026-12-30', ['provider' => 'Hostinger']);
        $this->fake();
        $renewals = app(Renewals::class);

        // Before 08:00 in Dar es Salaam nothing goes out.
        $this->assertSame(0, $renewals->remind(Carbon::parse('2026-12-10 07:30', self::TZ)));
        $this->assertSame(1, $renewals->remind());
        $this->assertSame(0, $renewals->remind());
        $this->assertSame([30], $hosting->fresh()->notified['steps']);
        Http::assertSent(fn (Request $r) => str_contains($r->url(), 'api.resend.com') && $r['to'] === ['owner@example.com']
            && str_contains($r['subject'], 'example.com') && str_contains($r['html'], 'Hostinger'));

        // 20 days left → 14 days left: the next step, once.
        $this->travelTo(Carbon::parse('2026-12-16 09:00', self::TZ));
        $this->assertSame(1, $renewals->remind());
        $this->assertSame(0, $renewals->remind());
        $this->assertSame([30, 14], $hosting->fresh()->notified['steps']);
        $this->assertSame(2, $this->mails());

        // Renewed: the new date starts its own steps, none due yet.
        $hosting->refresh();
        $hosting->moveTo(Carbon::parse('2027-12-30'));
        $hosting->save();
        $this->assertSame(0, $renewals->remind());
        $this->assertNotNull($hosting->fresh()->renewed_at);
    }

    public function test_a_late_or_expired_date_gets_one_reminder(): void
    {
        $site = $this->site();
        // Added 5 days before it ends: the 60, 30, 14 and 7 day steps go in one reminder.
        $domain = $this->renewal($site, 'domain', '2026-12-15', ['source' => 'manual']);
        $old = $this->renewal($this->site('old.example.com'), 'other', '2026-12-01');
        $gone = $this->renewal($this->site('gone.example.com', 'cancelled'), 'hosting', '2026-12-12');
        $this->fake();

        $this->assertSame(2, app(Renewals::class)->remind());
        $this->assertSame(1, $this->mails());
        $this->assertSame([60, 30, 14, 7], $domain->fresh()->notified['steps']);
        $this->assertContains(-1, $old->fresh()->notified['steps']);
        $this->assertNull($gone->fresh()->notified);

        $this->travelTo(Carbon::parse('2026-12-14 08:05', self::TZ));
        $this->assertSame(1, app(Renewals::class)->remind());
        $this->assertSame([60, 30, 14, 7, 1], $domain->fresh()->notified['steps']);
    }

    public function test_nothing_is_marked_sent_when_mail_is_not_set_up_or_refused(): void
    {
        $hosting = $this->renewal($this->site(), 'hosting', '2026-12-20');
        config(['services.resend.key' => null]);
        $this->fake(['api.resend.com/*' => Http::response(['message' => 'nope'], 422)]);
        $this->assertSame(0, app(Renewals::class)->remind());
        $this->assertNull($hosting->fresh()->notified);
        $this->assertSame(0, $this->mails());

        config(['services.resend.key' => 're_test']);
        try {
            app(Renewals::class)->remind();
            $this->fail('A refused e-mail should throw.');
        } catch (\RuntimeException) {
        }
        $this->assertNull($hosting->fresh()->notified);
    }

    public function test_the_care_plan_date_follows_the_site(): void
    {
        $site = $this->site();
        $site->renews_on = '2027-01-05';
        $site->save();
        Renewals::syncPlan($site);

        $plan = $site->renewals()->where('kind', 'plan')->sole();
        $this->assertSame(['2027-01-05', 'Basic Care'], [$plan->expires_on->toDateString(), $plan->label]);

        $this->fake();
        $this->actingAs(User::factory()->admin()->create())
            ->post("/admin/renewals/{$plan->id}/renewed", ['expires_on' => '2027-02-05'])->assertSessionHasNoErrors();
        $this->assertSame('2027-02-05', $site->fresh()->renews_on->toDateString());
        $this->assertSame('2027-02-05', $plan->fresh()->expires_on->toDateString());

        $site->renews_on = null;
        $site->save();
        Renewals::syncPlan($site);
        $this->assertSame(0, $site->renewals()->count());
    }

    public function test_the_renewals_page_and_its_actions(): void
    {
        $site = $this->site();
        $ssl = $this->renewal($site, 'ssl', '2027-04-01', ['source' => 'auto']);
        $this->fake();

        $this->get('/admin/renewals')->assertRedirect('/admin/login');
        $this->actingAs(User::factory()->create())->get('/admin/renewals')->assertNotFound();

        $admin = User::factory()->admin()->create();
        $this->actingAs($admin)->post('/admin/renewals', [
            'client_site_id' => $site->id, 'kind' => 'hosting', 'expires_on' => '2026-12-28', 'provider' => 'Hostinger', 'auto_renews' => true,
        ])->assertSessionHasNoErrors();
        $hosting = $site->renewals()->where('kind', 'hosting')->sole();
        $this->assertSame(['2026-12-28', 'manual', true], [$hosting->expires_on->toDateString(), $hosting->source, $hosting->auto_renews]);

        $this->actingAs($admin)->get('/admin/renewals')->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Renewals')
            ->has('renewals', 1) // the certificate is more than 90 days away
            ->where('renewals.0.kind', 'hosting')
            ->where('renewals.0.standing', 'In 18 days')
            ->where('counts.soon', 1)
            ->where('counts.total', 2)
            ->where('missing.0.need', ['domain']));
        $this->actingAs($admin)->get('/admin/renewals?show=all')->assertInertia(fn (Assert $p) => $p->has('renewals', 2));

        // Renewed: a new date, reminders start again.
        $hosting->forceFill(['notified' => ['for' => '2026-12-28', 'steps' => [30, 14], 'flags' => []]])->save();
        $this->actingAs($admin)->post("/admin/renewals/{$hosting->id}/renewed", ['expires_on' => '2027-12-28'])->assertSessionHasNoErrors();
        $hosting->refresh();
        $this->assertSame('2027-12-28', $hosting->expires_on->toDateString());
        $this->assertNotNull($hosting->renewed_at);
        $this->assertNull(Renewals::dueFor($hosting, Renewals::today()));

        // A certificate's date comes from the certificate only.
        $this->actingAs($admin)->put("/admin/renewals/{$ssl->id}", ['expires_on' => '2030-01-01', 'notes' => 'Auto'])->assertSessionHasNoErrors();
        $this->assertSame(['2027-04-01', 'Auto'], [$ssl->fresh()->expires_on->toDateString(), $ssl->fresh()->notes]);
        $this->actingAs($admin)->delete("/admin/renewals/{$ssl->id}")->assertSessionHasErrors('renewal');
        $this->actingAs($admin)->post("/admin/renewals/{$ssl->id}/renewed", ['expires_on' => '2027-03-01'])->assertStatus(422);

        $this->actingAs($admin)->delete("/admin/renewals/{$hosting->id}")->assertSessionHasNoErrors();
        $this->assertSame(1, $site->renewals()->count());
    }
}
