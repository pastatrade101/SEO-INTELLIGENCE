<?php

namespace Tests\Feature;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Models\MonitorDaily;
use App\Models\MonthlyReport;
use App\Models\User;
use App\Services\FormFinder;
use App\Services\MaintenanceEngine;
use App\Services\MonitorRollup;
use App\Services\MonthlyReports;
use App\Support\MonitorBoard;
use App\Support\MonthlyReportView;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Form checks: finding forms on a site, watching them, the board, the daily roll-up and the monthly report. */
class FormMonitorTest extends TestCase
{
    use RefreshDatabase;

    private const TZ = 'Africa/Dar_es_Salaam';

    private const ORG = '/api/v1/orgs/m-org/';

    private const FORM = '3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f';

    private string $web;

    /** @var list<array<string, mixed>> */
    private array $monitors = [];

    /** @var list<array<string, mixed>> */
    private array $posted = [];

    /** @var list<string> */
    private array $deleted = [];

    /** @var list<array<string, mixed>> The engine's check history, newest first. */
    private array $checkItems = [];

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.monitor.timezone' => self::TZ,
            'seo.monitor.form_check_at' => '06:00',
            'seo.monitor.form_spread_minutes' => 10,
        ]);
        FormFinder::$hostCheck = fn (string $h) => str_ends_with($h, 'acme-safaris.co.tz') || $h === 'widget.bokun.io';
        $this->web = (string) Str::uuid();
    }

    protected function tearDown(): void
    {
        FormFinder::$hostCheck = null;
        parent::tearDown();
    }

    private const HOME = <<<'HTML'
        <html><body>
          <form role="search" action="/"><input name="s"></form>
          <form id="newsletter" action="https://www.acme-safaris.co.tz/subscribe" method="post">
            <input type="email" name="email"><button>Join</button>
          </form>
          <a href="/about">About</a> <a href="/contact-us/">Contact us</a>
          <script src="https://widget.bokun.io/assets/js/loader.js"></script>
        </body></html>
        HTML;

    private const CONTACT = <<<'HTML'
        <html><body>
          <form id="login" action="/wp-login.php" method="post"><input name="log"><input type="password" name="pwd"></form>
          <form id="wpcf7-f12" action="/contact-us/#wpcf7-f12" method="post">
            <input type="hidden" name="_wpnonce" value="9f8e7d">
            <input name="your-name"><input type="email" name="your-email"><textarea name="your-message"></textarea>
            <input type="submit" value="Send">
          </form>
          <form class="quote" action="/quote-handler" method="post">
            <input name="arrival-date"><input name="adults"><textarea name="notes"></textarea>
          </form>
        </body></html>
        HTML;

    /** The client site, the engine and the site's pages. */
    private function fake(): void
    {
        $web = $this->web;
        $site = [
            'GET www.acme-safaris.co.tz /' => fn () => Http::response(self::HOME, 200, ['Content-Type' => 'text/html; charset=utf-8']),
            'GET www.acme-safaris.co.tz /contact-us/' => fn () => Http::response(self::CONTACT, 200, ['Content-Type' => 'text/html']),
            // A handler that answers only to submissions...
            'GET www.acme-safaris.co.tz /subscribe' => fn () => Http::response('Method Not Allowed', 405),
            // ...and one that does not exist for a plain visit.
            'GET www.acme-safaris.co.tz /quote-handler' => fn () => Http::response('Not found', 404),
        ];
        $engine = [
            'POST /api/v1/auth/login' => fn () => ['token' => 't'],
            'GET /api/v1/orgs' => fn () => [['id' => 'm-org', 'slug' => 'maintenance-clients']],
            'GET '.self::ORG."websites/$web/monitors" => fn () => $this->monitors,
            'POST '.self::ORG."websites/$web/monitors" => function (Request $r) {
                $data = json_decode($r->body(), true);
                $this->posted[] = $data;
                $m = $data + ['id' => (string) Str::uuid(), 'state' => 'unknown', 'enabled' => true, 'consecutive_failures' => 0];
                $this->monitors[] = $m;

                return $m;
            },
            'DELETE '.self::ORG.'monitors/*' => function (Request $r) {
                $this->deleted[] = basename(parse_url($r->url(), PHP_URL_PATH));

                return [];
            },
            'PATCH '.self::ORG.'monitors/*' => fn () => [],
            'GET '.self::ORG.'monitors/*/checks' => fn () => ['items' => $this->checkItems],
            'GET '.self::ORG.'incidents' => fn () => ['items' => []],
            'GET '.self::ORG.'notification-channels' => fn () => [],
        ];
        Http::preventStrayRequests();
        Http::fake(function (Request $r) use ($site, $engine) {
            $path = parse_url($r->url(), PHP_URL_PATH) ?: '/';
            $host = parse_url($r->url(), PHP_URL_HOST);
            if ($host === 'engine.test') {
                foreach ($engine as $pattern => $body) {
                    if (Str::is($pattern, $r->method().' '.$path)) {
                        $out = $body($r);

                        return is_array($out) ? Http::response($out) : $out;
                    }
                }

                return null;
            }
            $key = $r->method().' '.$host.' '.$path;

            return isset($site[$key]) ? $site[$key]() : Http::response('Not found', 404, ['Content-Type' => 'text/html']);
        });
    }

    private function site(string $status = 'active'): ClientSite
    {
        $client = Client::firstOrCreate(['name' => 'Acme Safaris']);
        $site = new ClientSite(['status' => $status, 'plan_id' => MaintenancePlan::where('code', 'basic')->value('id')]);
        $site->forceFill([
            'client_id' => $client->id, 'url' => 'https://www.acme-safaris.co.tz', 'host' => 'www.acme-safaris.co.tz',
            'engine_website_id' => $this->web, 'created_at' => Carbon::parse('2026-11-20 09:00', self::TZ),
        ])->save();

        return $site;
    }

    public function test_finds_forms_and_widgets_on_the_home_and_contact_pages(): void
    {
        $this->fake();
        $site = $this->site();
        $admin = User::factory()->admin()->create();

        $this->actingAs(User::factory()->create())->getJson("/admin/sites/{$site->id}/forms/scan")->assertNotFound();
        $scan = $this->actingAs($admin)->getJson("/admin/sites/{$site->id}/forms/scan")->assertOk()->json();

        $this->assertSame(['Home page', 'Contact page'], array_column($scan['pages'], 'label'));
        $this->assertSame('https://www.acme-safaris.co.tz/contact-us/', $scan['pages'][1]['url']);
        $found = collect($scan['found'])->keyBy('type');
        // The search and login forms are left out.
        $this->assertEqualsCanonicalizing(['Newsletter form', 'Booking widget (Bókun)', 'Contact form', 'Booking form'], $found->keys()->all());

        $contact = $found['Contact form'];
        $this->assertSame('#wpcf7-f12', $contact['selector']);
        $this->assertSame(['your-name', 'your-email', 'your-message'], $contact['fields']);
        $this->assertSame('https://www.acme-safaris.co.tz/contact-us/', $contact['action']);
        $this->assertTrue($contact['token']);
        $this->assertFalse($contact['skip_action']);
        $this->assertNull($contact['action_status'], 'it sends to its own page: no extra visit');

        $news = $found['Newsletter form'];
        $this->assertSame(405, $news['action_status']);
        $this->assertFalse($news['skip_action'], 'a 405 answer is fine: the address exists');

        $quote = $found['Booking form'];
        $this->assertNull($quote['selector'], 'no id: matched by its fields');
        $this->assertTrue($quote['skip_action']);
        $this->assertStringContainsString('answers HTTP 404 to a plain visit', $quote['note']);

        $widget = $found['Booking widget (Bókun)'];
        $this->assertSame('widget', $widget['kind']);
        $this->assertSame('widget.bokun.io', $widget['script']);
        $this->assertFalse($contact['watched']);
    }

    public function test_watches_the_picked_forms_every_morning(): void
    {
        $this->fake();
        $site = $this->site();
        $admin = User::factory()->admin()->create();
        Carbon::setTestNow(Carbon::parse('2026-12-14 14:30', self::TZ));
        $contact = [
            'kind' => 'form', 'name' => 'Contact form · contact page', 'page' => 'https://www.acme-safaris.co.tz/contact-us/',
            'selector' => '#wpcf7-f12', 'fields' => ['your-name', 'your-email', 'your-message'], 'script' => null, 'skip_action' => false,
        ];
        $widget = [
            'kind' => 'widget', 'name' => 'Booking widget (Bókun) · home page', 'page' => 'https://www.acme-safaris.co.tz/',
            'selector' => null, 'fields' => [], 'script' => 'widget.bokun.io', 'skip_action' => false,
        ];

        // Only pages of the site itself.
        $this->actingAs($admin)->from("/admin/sites/{$site->id}")
            ->post("/admin/sites/{$site->id}/forms", ['forms' => [array_merge($contact, ['page' => 'https://elsewhere.example/contact'])]])
            ->assertSessionHasErrors('forms.0.page');
        $this->assertSame([], $this->posted);

        $this->actingAs($admin)->from("/admin/sites/{$site->id}")
            ->post("/admin/sites/{$site->id}/forms", ['forms' => [$contact, $widget]])
            ->assertRedirect("/admin/sites/{$site->id}")
            ->assertSessionHas('notice', fn ($n) => str_contains($n, 'Watching 2 forms') && str_contains($n, 'every morning from 06:00'));

        $this->assertCount(2, $this->posted);
        [$form, $book] = $this->posted;
        $this->assertSame('form', $form['kind']);
        $this->assertSame('https://www.acme-safaris.co.tz/contact-us/', $form['target']);
        $this->assertSame(['selector' => '#wpcf7-f12', 'fields' => ['your-name', 'your-email', 'your-message']], $form['config']);
        $this->assertSame(86400, $form['interval_seconds']);
        $this->assertSame(2, $form['failure_threshold']);
        $first = Carbon::parse($form['first_check_at'])->setTimezone(self::TZ);
        $this->assertSame('2026-12-15', $first->toDateString(), 'after 06:00: tomorrow morning');
        $this->assertTrue($first->between(Carbon::parse('2026-12-15 06:00', self::TZ), Carbon::parse('2026-12-15 06:10', self::TZ)));
        $this->assertSame(['script' => 'widget.bokun.io'], $book['config']);

        // Picking the same form again adds nothing.
        $this->actingAs($admin)->from("/admin/sites/{$site->id}")
            ->post("/admin/sites/{$site->id}/forms", ['forms' => [$contact]])
            ->assertSessionHas('notice', 'Those forms are already watched.');
        $this->assertCount(2, $this->posted);
        $scan = $this->actingAs($admin)->getJson("/admin/sites/{$site->id}/forms/scan")->json('found');
        $this->assertTrue(collect($scan)->firstWhere('type', 'Contact form')['watched']);

        // Before 06:00 the first check is the same morning.
        $this->assertSame('2026-12-15', MaintenanceEngine::nextFormCheck(Carbon::parse('2026-12-15 05:00', self::TZ))->toDateString());

        // The site page lists them apart from the other checks, with a remove link.
        $this->actingAs($admin)->get("/admin/sites/{$site->id}?find=forms")->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Sites/Show')
            ->where('find_forms', true)
            ->where('monitors.0.kind', 'form')
            ->where('monitors.0.form.fields', ['your-name', 'your-email', 'your-message'])
            ->where('monitors.1.form.script', 'widget.bokun.io')
            ->has('site.forms_scan'));

        // Stop watching: only the site's own monitors.
        $other = (string) Str::uuid();
        $this->actingAs($admin)->delete("/admin/sites/{$site->id}/forms/$other")->assertNotFound();
        $id = $this->monitors[0]['id'];
        $this->actingAs($admin)->from("/admin/sites/{$site->id}")->delete("/admin/sites/{$site->id}/forms/$id")
            ->assertSessionHas('notice');
        $this->assertSame([$id], $this->deleted);
        Carbon::setTestNow();
    }

    public function test_board_shows_the_last_form_check_and_a_failing_morning(): void
    {
        $this->fake();
        $site = $this->site();
        $home = ['id' => (string) Str::uuid(), 'kind' => 'http', 'name' => 'Home page', 'state' => 'up', 'enabled' => true, 'interval_seconds' => 300, 'consecutive_failures' => 0];
        $form = ['id' => self::FORM, 'kind' => 'form', 'name' => 'Contact form', 'state' => 'up', 'enabled' => true, 'interval_seconds' => 86400,
            'consecutive_failures' => 0, 'last_checked_at' => '2026-12-14T03:04:00Z'];
        $rows = fn (array $monitors) => (new MonitorBoard(app(MaintenanceEngine::class)))->row($site, ['monitors' => $monitors, 'http_checks' => [], 'ssl_check' => null], []);

        $ok = $rows([$home, $form]);
        $this->assertSame('green', $ok['light']);
        $this->assertSame(['count' => 1, 'failing' => 0, 'state' => 'passed', 'last_checked_at' => '2026-12-14T03:04:00Z'], $ok['forms']);

        // One failing morning: amber, not yet an incident.
        $first = $rows([$home, ['consecutive_failures' => 1] + $form]);
        $this->assertSame('amber', $first['light']);
        $this->assertSame('failing', $first['forms']['state']);
        // Two: the form is down, which is red.
        $this->assertSame('red', $rows([$home, ['state' => 'down', 'consecutive_failures' => 2] + $form])['light']);
        $this->assertNull($rows([$home])['forms']);
    }

    public function test_daily_rollup_keeps_the_reason_and_the_report_explains_failed_days(): void
    {
        $this->fake();
        $site = $this->site();
        $this->monitors = [['id' => self::FORM, 'kind' => 'form', 'name' => 'Contact form · contact page', 'target' => 'https://www.acme-safaris.co.tz/contact-us/',
            'interval_seconds' => 86400, 'state' => 'up', 'enabled' => true, 'created_at' => '2026-11-20T06:00:00Z']];

        // The roll-up writes the failing check's reason.
        $this->checkItems = [
            ['checked_at' => '2026-12-10T03:05:00Z', 'outcome' => 'up', 'latency_ms' => 800, 'error' => null],
            ['checked_at' => '2026-12-09T03:05:00Z', 'outcome' => 'down', 'latency_ms' => 700, 'error' => 'the form is missing a field: your-email'],
        ];
        MonitorDaily::insert(['client_site_id' => $site->id, 'monitor_id' => self::FORM, 'kind' => 'form', 'day' => '2026-12-08', 'checks' => 1, 'up' => 1,
            'degraded' => 0, 'down' => 0, 'downtime_minutes' => 0, 'created_at' => now(), 'updated_at' => now()]);
        app(MonitorRollup::class)->run(Carbon::parse('2026-12-11 08:00', self::TZ), $site);
        $nine = MonitorDaily::where('monitor_id', self::FORM)->where('day', '2026-12-09')->first();
        $this->assertSame(1, $nine->down);
        $this->assertSame('the form is missing a field: your-email', $nine->note);
        $this->assertNull(MonitorDaily::where('monitor_id', self::FORM)->where('day', '2026-12-10')->value('note'));

        // December: 10 days checked, one failed with its reason.
        foreach (range(1, 7) as $d) {
            MonitorDaily::insert(['client_site_id' => $site->id, 'monitor_id' => self::FORM, 'kind' => 'form', 'day' => sprintf('2026-12-%02d', $d), 'checks' => 1,
                'up' => 1, 'degraded' => 0, 'down' => 0, 'downtime_minutes' => 0, 'created_at' => now(), 'updated_at' => now()]);
        }
        Carbon::setTestNow(Carbon::parse('2026-12-11 08:00', self::TZ));
        $r = (new MonthlyReport)->forceFill(['month' => '2026-12', 'client_site_id' => $site->id]);
        $metrics = app(MonthlyReports::class)->metrics($r);
        $this->assertSame([[
            'name' => 'Contact form · contact page',
            'page' => 'https://www.acme-safaris.co.tz/contact-us/',
            'days_checked' => 10,
            'days_passed' => 9,
            'failures' => [['day' => '2026-12-09', 'note' => 'the form is missing a field: your-email']],
        ]], $metrics['forms']);

        $r->metrics = $metrics;
        $rows = MonthlyReportView::of($r)->formRows();
        $this->assertSame('9 of 10 days passed', $rows[0]['result']);
        $this->assertSame('warn', $rows[0]['tone']);
        $this->assertSame(['9 Dec: The form is missing a field: your-email.'], $rows[0]['failures']);
        $this->assertSame('acme-safaris.co.tz/contact-us', $rows[0]['page']);
        $this->assertSame('A form stopped working', MonthlyReportView::happened('Form check failed 2 days running: Contact form'));

        $html = view('reports.monthly', ['v' => MonthlyReportView::of($r), 'r' => $r, 'pdf' => false])->render();
        $this->assertStringContainsString('Form checks', $html);
        $this->assertStringContainsString('9 of 10 days passed', $html);
        $this->assertStringContainsString('The form is missing a field: your-email.', $html);
        $this->assertFalse(MonthlyReportView::of($r)->formsOwnPage());
        $this->assertStringContainsString('Page 5 of 5', $html);

        // Many failed days: three reasons, a count of the rest, and a page of their own.
        $busy = $metrics;
        $busy['forms'][0]['failures'] = array_map(fn ($d) => ['day' => "2026-12-0$d", 'note' => 'the address the form sends to fails (HTTP 500)'], range(1, 6));
        $busy['forms'][] = ['name' => 'Booking form', 'page' => 'https://www.acme-safaris.co.tz/book', 'days_checked' => 10, 'days_passed' => 10, 'failures' => []];
        $busy['forms'][] = ['name' => 'Newsletter form', 'page' => 'https://www.acme-safaris.co.tz/', 'days_checked' => 10, 'days_passed' => 10, 'failures' => []];
        $busy['renewals'] = array_map(fn ($k) => ['kind' => $k, 'label' => $k, 'provider' => null, 'expires_on' => '2027-06-01', 'auto_renews' => false], ['domain', 'ssl', 'hosting']);
        $busy['watched'] = array_map(fn ($k) => ['kind' => $k, 'name' => $k, 'interval_seconds' => 3600, 'state' => 'up'], ['http', 'ssl', 'dns', 'robots', 'sitemap']);
        $r->metrics = $busy;
        $lines = MonthlyReportView::of($r)->formRows()[0]['failures'];
        $this->assertCount(4, $lines);
        $this->assertSame('And 3 more days.', $lines[3]);
        $this->assertTrue(MonthlyReportView::of($r)->formsOwnPage());
        $html = view('reports.monthly', ['v' => MonthlyReportView::of($r), 'r' => $r, 'pdf' => false])->render();
        $this->assertStringContainsString('Page 4 of 6', $html);
        $this->assertStringContainsString('Page 6 of 6', $html);
        Carbon::setTestNow();
    }
}
