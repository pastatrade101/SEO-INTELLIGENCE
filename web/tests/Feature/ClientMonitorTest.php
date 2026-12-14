<?php

namespace Tests\Feature;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Models\User;
use App\Services\SeoEngine;
use App\Support\MonitorBoard;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Client Site Monitor: its own engine organization, adding sites, the board, incidents, plans. */
class ClientMonitorTest extends TestCase
{
    use RefreshDatabase;

    private const API = 'engine.test/api/v1/';

    private const ORG = 'engine.test/api/v1/orgs/m-org/';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => null,
            'seo.monitor.alert_email' => 'owner@example.com',
            'seo.monitor.board_cache_seconds' => 0,
        ]);
    }

    private function admin(): static
    {
        return $this->actingAs(User::factory()->admin()->create());
    }

    /** @param  array<string, mixed>  $routes */
    private function fakeEngine(array $routes = []): void
    {
        Http::preventStrayRequests();
        Http::fake($routes + [
            self::API.'auth/login' => Http::response(['token' => 't']),
            self::API.'orgs' => Http::response([
                ['id' => 'm-org', 'slug' => 'maintenance-clients', 'name' => 'Maintenance clients'],
                ['id' => 'pub-org', 'slug' => 'pastatrade', 'name' => 'Pastatrade'],
            ]),
        ]);
    }

    private function sent(string $method, string $suffix): int
    {
        return Http::recorded(fn (Request $r) => $r->method() === $method && str_ends_with(explode('?', $r->url())[0], $suffix))->count();
    }

    private function site(string $host = 'example.com', string $status = 'active', ?string $plan = 'basic'): ClientSite
    {
        $client = Client::firstOrCreate(['name' => 'Acme Safaris']);
        $site = new ClientSite(['status' => $status, 'plan_id' => $plan ? MaintenancePlan::where('code', $plan)->value('id') : null]);
        $site->forceFill(['client_id' => $client->id, 'url' => "https://$host", 'host' => $host, 'engine_website_id' => (string) Str::uuid()])->save();

        return $site;
    }

    /** @return array<string, mixed> */
    private static function monitor(string $kind, string $state = 'up', array $extra = []): array
    {
        return $extra + [
            'id' => "mon-$kind", 'kind' => $kind, 'name' => ucfirst($kind), 'target' => 'https://example.com/', 'enabled' => true,
            'state' => $state, 'interval_seconds' => 300, 'last_checked_at' => now()->toIso8601String(),
            'last_state_change_at' => now()->subHour()->toIso8601String(),
        ];
    }

    public function test_the_monitor_pages_are_for_admins_only(): void
    {
        $this->get('/admin/sites')->assertRedirect('/admin/login');
        $this->actingAs(User::factory()->create())->get('/admin/sites')->assertNotFound();
        $this->actingAs(User::factory()->create())->get('/admin/incidents')->assertNotFound();
    }

    public function test_the_public_check_never_uses_the_maintenance_organization(): void
    {
        $this->fakeEngine();

        $this->assertSame('pub-org', app(SeoEngine::class)->orgId());
    }

    public function test_setup_creates_the_organization_and_the_alert_channel_once(): void
    {
        Http::preventStrayRequests();
        Http::fake([
            self::API.'auth/login' => Http::response(['token' => 't']),
            self::API.'orgs' => Http::sequence()
                ->push([['id' => 'pub-org', 'slug' => 'pastatrade']])
                ->push(['id' => 'm-org', 'slug' => 'maintenance-clients'], 201),
            self::ORG.'notification-channels' => Http::sequence()
                ->push([])
                ->push(['id' => 'ch-1', 'kind' => 'email', 'config' => ['recipients' => ['owner@example.com']]], 201)
                ->push([['id' => 'ch-1', 'kind' => 'email', 'config' => ['recipients' => ['owner@example.com']]]]),
        ]);

        $this->artisan('monitor:setup')->expectsOutputToContain('Alerts are e-mailed to owner@example.com')->assertSuccessful();
        $this->artisan('monitor:setup')->assertSuccessful();

        Http::assertSent(fn (Request $r) => $r->method() === 'POST' && str_ends_with($r->url(), '/orgs') && $r['slug'] === 'maintenance-clients');
        $this->assertSame(1, $this->sent('POST', '/notification-channels'));
        Http::assertSent(fn (Request $r) => $r->method() === 'POST' && str_ends_with($r->url(), '/notification-channels')
            && $r['recipients'] === ['owner@example.com'] && $r['min_severity'] === 'warning');
    }

    public function test_adding_a_site_creates_the_website_and_its_five_monitors(): void
    {
        [$client, $project, $web] = [(string) Str::uuid(), (string) Str::uuid(), (string) Str::uuid()];
        $this->fakeEngine([
            'https://example.com/robots.txt' => Http::response("User-agent: *\nSitemap: https://example.com/sitemap_index.xml\nSitemap: https://elsewhere.org/x.xml"),
            'https://example.com/' => Http::response('ok'),
            self::ORG.'workspaces*' => Http::response(['items' => [['id' => 'ws-1']]]),
            self::ORG.'clients' => Http::response(['id' => $client], 201),
            self::ORG.'projects' => Http::response(['id' => $project], 201),
            self::ORG."websites/$web/environments" => Http::response(['id' => 'env-1'], 201),
            self::ORG."websites/$web/monitors" => Http::response(['id' => 'm'], 201),
            self::ORG.'websites' => Http::response(['id' => $web], 201),
        ]);

        $this->admin()->post('/admin/sites', [
            'url' => 'https://Example.com/some/page', 'client_name' => 'Acme Safaris',
            'plan_id' => MaintenancePlan::where('code', 'basic')->value('id'), 'status' => 'active',
        ])->assertRedirect()->assertSessionHasNoErrors();

        $site = ClientSite::sole();
        $this->assertSame(['example.com', 'https://example.com', $web, 'Acme Safaris'], [$site->host, $site->url, $site->engine_website_id, $site->client->name]);
        $this->assertSame([$client, $project], [$site->client->engine_client_id, $site->client->engine_project_id]);
        Http::assertSent(fn (Request $r) => str_ends_with($r->url(), '/orgs/m-org/websites') && $r['primary_domain'] === 'example.com' && $r['project_id'] === $project);

        $monitors = Http::recorded(fn (Request $r) => $r->method() === 'POST' && str_ends_with($r->url(), "/websites/$web/monitors"))->map(fn ($p) => $p[0]->data())->keyBy('kind');
        $this->assertSame(['http', 'ssl', 'dns', 'robots', 'sitemap'], $monitors->keys()->all());
        $this->assertSame(['https://example.com/', 300], [$monitors['http']['target'], $monitors['http']['interval_seconds']]);
        $this->assertSame('example.com', $monitors['ssl']['target']);
        $this->assertSame(['A', 'AAAA', 'NS', 'MX'], $monitors['dns']['config']['record_types']);
        $this->assertSame('https://example.com/sitemap_index.xml', $monitors['sitemap']['target']);
        // Never in the public organization.
        Http::assertNotSent(fn (Request $r) => str_contains($r->url(), '/orgs/pub-org/'));
    }

    public function test_private_addresses_and_duplicates_are_refused(): void
    {
        $this->fakeEngine();
        $this->site('example.com');

        $this->admin()->post('/admin/sites', ['url' => 'localhost', 'client_name' => 'X', 'status' => 'active'])->assertSessionHasErrors('url');
        $this->post('/admin/sites', ['url' => '10.0.0.5', 'client_name' => 'X', 'status' => 'active'])->assertSessionHasErrors('url');
        $this->post('/admin/sites', ['url' => 'intranet.local', 'client_name' => 'X', 'status' => 'active'])->assertSessionHasErrors('url');

        Http::fake(['https://www.example.com/' => Http::response('ok')]);
        $this->post('/admin/sites', ['url' => 'www.example.com', 'client_name' => 'X', 'status' => 'active'])
            ->assertSessionHasErrors(['url' => 'example.com is already on the board.']);
        $this->assertSame(0, $this->sent('POST', '/websites'));
    }

    public function test_the_board_shows_a_light_uptime_and_certificate_per_site(): void
    {
        $down = $this->site('z-down.example.com');
        $fine = $this->site('fine.example.com');
        $paused = $this->site('a-paused.example.com', 'paused');
        $checks = fn (int $up, int $down) => ['items' => array_merge(
            array_fill(0, $down, ['outcome' => 'down', 'checked_at' => now()->subMinutes(5)->toIso8601String(), 'latency_ms' => null, 'error' => 'connection refused']),
            array_fill(0, $up, ['outcome' => 'up', 'checked_at' => now()->subHours(2)->toIso8601String(), 'latency_ms' => 420]),
            [['outcome' => 'down', 'checked_at' => now()->subDays(2)->toIso8601String(), 'latency_ms' => null]],
        )];
        $this->fakeEngine([
            self::ORG."websites/{$down->engine_website_id}/monitors" => Http::response([self::monitor('http', 'down', ['id' => 'h-down']), self::monitor('ssl', 'up', ['id' => 's-down'])]),
            self::ORG."websites/{$fine->engine_website_id}/monitors" => Http::response([self::monitor('http', 'up', ['id' => 'h-fine']), self::monitor('ssl', 'up', ['id' => 's-fine']), self::monitor('robots')]),
            self::ORG."websites/{$paused->engine_website_id}/monitors" => Http::response([self::monitor('http', 'up', ['id' => 'h-p', 'enabled' => false])]),
            self::ORG.'monitors/h-down/checks*' => Http::response($checks(3, 1)),
            self::ORG.'monitors/h-fine/checks*' => Http::response($checks(4, 0)),
            self::ORG.'monitors/h-p/checks*' => Http::response(['items' => []]),
            self::ORG.'notification-channels' => Http::response([['id' => 'ch', 'kind' => 'email', 'enabled' => true, 'config' => ['recipients' => ['owner@example.com']]]]),
            self::ORG.'monitors/s-*' => Http::response(['items' => [['outcome' => 'up', 'checked_at' => now()->toIso8601String(), 'details' => ['days_remaining' => 41]]]]),
            self::ORG.'incidents*' => Http::sequence()
                ->push(['items' => [
                    ['id' => 'i-1', 'website_id' => $down->engine_website_id, 'dedup_key' => 'monitor:h-down', 'severity' => 'critical', 'title' => 'Website is down'],
                    ['id' => 'i-2', 'website_id' => null, 'dedup_key' => 'monitor-offline', 'severity' => 'critical', 'title' => 'Monitor offline: the checking server cannot reach the internet', 'opened_at' => now()->toIso8601String()],
                ]])
                ->push(['items' => []]),
        ]);

        $this->admin()->get('/admin/sites')->assertOk()->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Sites/Index')
            ->where('counts', ['all' => 3, 'red' => 1, 'amber' => 0, 'green' => 1, 'grey' => 1])
            ->where('alerts_to', ['owner@example.com'])
            ->where('offline.title', 'Monitor offline: the checking server cannot reach the internet')
            ->where('sites.0.host', 'z-down.example.com')
            ->where('sites.0.light', 'red')
            ->where('sites.0.uptime.percent', 75)
            ->where('sites.0.uptime.checks', 4)
            ->where('sites.0.home.error', 'connection refused')
            ->where('sites.0.incidents', 1)
            ->where('sites.0.ssl_days', 41)
            ->where('sites.1.light', 'green')
            ->where('sites.1.uptime.percent', 100)
            ->where('sites.1.home.latency_ms', 420)
            ->where('sites.2.light', 'grey')
            ->where('sites.2.host', 'a-paused.example.com')
            ->where('sites.2.monitors.0.state', 'off'));
    }

    public function test_pausing_a_site_switches_its_monitors_off_and_a_plan_change_moves_the_interval(): void
    {
        $site = $this->site();
        $this->fakeEngine([
            self::ORG."websites/{$site->engine_website_id}/monitors" => Http::response([self::monitor('http'), self::monitor('ssl', 'up', ['interval_seconds' => 43200])]),
            self::ORG.'monitors/*' => Http::response(['id' => 'x']),
        ]);
        $standard = MaintenancePlan::where('code', 'standard')->value('id');

        $this->admin()->put("/admin/sites/{$site->id}", ['plan_id' => $standard, 'status' => 'paused'])->assertSessionHasNoErrors();

        $this->assertSame(['paused', $standard], [$site->fresh()->status, $site->fresh()->plan_id]);
        Http::assertSent(fn (Request $r) => $r->method() === 'PATCH' && str_ends_with($r->url(), '/monitors/mon-http') && ($r->data()['interval_seconds'] ?? null) === 60);
        Http::assertNotSent(fn (Request $r) => $r->method() === 'PATCH' && str_ends_with($r->url(), '/monitors/mon-ssl') && isset($r->data()['interval_seconds']));
        $this->assertSame(2, Http::recorded(fn (Request $r) => $r->method() === 'PATCH' && $r->data() === ['enabled' => false])->count());
    }

    public function test_removing_a_site_deletes_its_engine_website(): void
    {
        $site = $this->site();
        $this->fakeEngine([self::ORG."websites/{$site->engine_website_id}" => Http::response(null, 204)]);

        $this->admin()->delete("/admin/sites/{$site->id}")->assertRedirect('/admin/sites');

        $this->assertModelMissing($site);
        $this->assertSame(1, $this->sent('DELETE', "/websites/{$site->engine_website_id}"));
        $this->assertSame(1, Client::count());
    }

    public function test_incidents_can_be_acknowledged_and_resolved_with_a_note(): void
    {
        $site = $this->site();
        $id = (string) Str::uuid();
        $this->fakeEngine([
            self::ORG."incidents/$id/*" => Http::response(['id' => $id]),
            self::ORG.'incidents*' => Http::response(['items' => [[
                'id' => $id, 'website_id' => $site->engine_website_id, 'title' => 'Website is down: Home page', 'severity' => 'critical',
                'status' => 'open', 'opened_at' => now()->toIso8601String(), 'event_count' => 2,
            ]]]),
        ]);

        $this->admin()->get('/admin/incidents?status=open')->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Incidents')
            ->has('incidents', 1)
            ->where('incidents.0.site.host', 'example.com')
            ->where('incidents.0.acknowledge', route('admin.incidents.acknowledge', $id)));

        $this->post("/admin/incidents/$id/acknowledge")->assertSessionHas('notice');
        $this->post("/admin/incidents/$id/resolve", ['note' => ''])->assertSessionHasErrors('note');
        $this->post("/admin/incidents/$id/resolve", ['note' => 'Host restarted the server'])->assertSessionHas('notice');

        $this->assertSame(1, $this->sent('POST', "/incidents/$id/acknowledge"));
        Http::assertSent(fn (Request $r) => str_ends_with($r->url(), "/incidents/$id/resolve") && $r['note'] === 'Host restarted the server');
    }

    public function test_a_plan_price_and_interval_can_be_changed(): void
    {
        $site = $this->site();
        $this->fakeEngine([
            self::ORG."websites/{$site->engine_website_id}/monitors" => Http::response([self::monitor('http')]),
            self::ORG.'monitors/*' => Http::response(['id' => 'x']),
        ]);
        $basic = MaintenancePlan::where('code', 'basic')->first();

        $this->admin()->put("/admin/plans/{$basic->id}", ['name' => 'Basic Care', 'monthly_fee' => 150000, 'currency' => 'tzs', 'http_interval_seconds' => 120, 'active' => true])
            ->assertSessionHasNoErrors();

        $this->assertEquals([150000, 'TZS', 120], [(float) $basic->fresh()->monthly_fee, $basic->fresh()->currency, $basic->fresh()->http_interval_seconds]);
        Http::assertSent(fn (Request $r) => $r->method() === 'PATCH' && ($r->data()['interval_seconds'] ?? null) === 120);
        $this->get('/admin/plans')->assertInertia(fn (Assert $p) => $p->where('monthly_total', ['TZS' => 150000])->where('plans.0.sites', 1));
    }

    public function test_a_client_keeps_contacts_and_report_recipients(): void
    {
        $client = $this->site()->client;

        $this->admin()->put("/admin/clients/{$client->id}", ['name' => 'Acme Safaris', 'report_emails' => 'Boss@acme.co.tz; ops@acme.co.tz, boss@acme.co.tz', 'report_language' => 'en'])
            ->assertSessionHasNoErrors();
        $this->assertSame(['boss@acme.co.tz', 'ops@acme.co.tz'], $client->fresh()->report_emails);

        $this->put("/admin/clients/{$client->id}", ['name' => 'Acme Safaris', 'report_emails' => 'not-an-email', 'report_language' => 'en'])
            ->assertSessionHasErrors('report_emails');
    }

    public function test_uptime_counts_slow_checks_as_up_and_ignores_older_than_a_day(): void
    {
        $at = fn (int $h) => now()->subHours($h)->toIso8601String();

        $this->assertNull(MonitorBoard::uptime([]));
        $this->assertSame(['percent' => 66.67, 'checks' => 3, 'since' => $at(20)], MonitorBoard::uptime([
            ['outcome' => 'up', 'checked_at' => $at(1)],
            ['outcome' => 'degraded', 'checked_at' => $at(2)],
            ['outcome' => 'down', 'checked_at' => $at(20)],
            ['outcome' => 'down', 'checked_at' => $at(30)],
        ]));
    }
}
