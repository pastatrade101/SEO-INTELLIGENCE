<?php

namespace Tests\Feature;

use App\Models\Client;
use App\Models\ClientSite;
use App\Models\MaintenancePlan;
use App\Models\MonitorDaily;
use App\Models\MonthlyReport;
use App\Models\User;
use App\Services\MonitorRollup;
use App\Services\MonthlyReports;
use App\Support\MonthlyReportView;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Daily roll-ups, monthly reports (start on the 1st, build, notice), the PDF and sending it. */
class MonthlyReportTest extends TestCase
{
    use RefreshDatabase;

    private const TZ = 'Africa/Dar_es_Salaam';

    private const ORG = '/api/v1/orgs/m-org/';

    private const MON = '6f1c2a3b-4d5e-4f60-8a71-92b3c4d5e6f7';

    private const CRAWL = '1d2e3f40-5a6b-4c7d-8e9f-a0b1c2d3e4f5';

    private const OLD_CRAWL = '9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d';

    private string $web;

    private bool $crawlDone = false;

    /** @var list<array<string, mixed>> */
    private array $checkPages = [];

    /** @var list<array<string, mixed>> */
    private array $crawls = [];

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.monitor.alert_email' => 'owner@example.com',
            'seo.monitor.timezone' => self::TZ,
            'seo.monitor.report_max_pages' => 500,
            'services.resend.key' => 're_test',
            'seo.quote.from' => 'SEO Check <hello@example.com>',
        ]);
        $this->web = (string) Str::uuid();
    }

    /**
     * The engine and Resend, by method and path.
     *
     * @param  array<string, mixed>  $routes
     */
    private function fake(array $routes = []): void
    {
        $web = $this->web;
        $routes += [
            'POST /api/v1/auth/login' => ['token' => 't'],
            'GET /api/v1/orgs' => [['id' => 'm-org', 'slug' => 'maintenance-clients']],
            'GET '.self::ORG."websites/$web/monitors" => [[
                'id' => self::MON, 'kind' => 'http', 'name' => 'Home page', 'interval_seconds' => 300,
                'state' => 'up', 'enabled' => true, 'created_at' => '2026-11-20T06:00:00Z',
            ]],
            'GET '.self::ORG.'monitors/'.self::MON.'/checks' => fn () => array_shift($this->checkPages) ?? ['items' => []],
            'GET '.self::ORG."websites/$web/crawls" => fn () => ['items' => $this->crawls],
            'GET '.self::ORG."websites/$web" => ['id' => $web, 'crawl_config' => ['max_pages' => 500, 'respect_robots' => true]],
            'POST '.self::ORG."websites/$web/crawls" => ['id' => self::CRAWL, 'status' => 'queued'],
            'GET '.self::ORG.'crawls/*' => fn () => $this->crawlDone
                ? ['id' => self::CRAWL, 'status' => 'completed', 'analysis' => ['score' => 88], 'finished_at' => now()->toIso8601String(), 'pages_crawled' => 40, 'pages_discovered' => 40]
                : ['id' => self::CRAWL, 'status' => 'running', 'analysis' => null, 'pages_crawled' => 12, 'pages_discovered' => 40],
            'GET '.self::ORG."websites/$web/report/full" => [
                'health' => ['score' => 88, 'label' => 'Good'],
                'summary' => ['pages_checked' => 40, 'open_findings' => 7, 'changes_since_previous_crawl' => ['resolved' => 2]],
                'changes' => [['kind' => 'resolved', 'title' => 'Pages without a title'], ['kind' => 'opened', 'title' => 'Slow page']],
                'action_plan' => [
                    ['title' => 'Compress large images', 'recommendation' => 'Save photos as WebP.', 'impact' => 'high', 'severity' => 'high', 'affected_pages' => 12],
                    ['title' => 'Add meta descriptions', 'recommendation' => 'Write one per page.', 'impact' => 'medium', 'severity' => 'medium', 'affected_pages' => 5],
                ],
            ],
            'GET '.self::ORG.'incidents' => ['items' => [
                ['id' => 'i1', 'source' => 'monitor', 'title' => 'Website is down: Home page', 'severity' => 'critical', 'status' => 'resolved',
                    'opened_at' => '2026-12-05T07:00:00Z', 'resolved_at' => '2026-12-05T07:15:00Z', 'resolution' => 'recovered'],
                ['id' => 'i2', 'source' => 'crawl', 'title' => 'New critical finding', 'severity' => 'warning', 'status' => 'open', 'opened_at' => '2026-12-09T07:00:00Z'],
                ['id' => 'i3', 'source' => 'monitor', 'title' => 'TLS certificate degraded: Certificate', 'severity' => 'warning', 'status' => 'resolved',
                    'opened_at' => '2026-11-28T07:00:00Z', 'resolved_at' => '2026-11-28T08:00:00Z'],
            ]],
            'POST /emails' => ['id' => 'em_1'],
        ];
        Http::preventStrayRequests();
        Http::fake(function (Request $r) use ($routes) {
            $key = $r->method().' '.parse_url($r->url(), PHP_URL_PATH);
            foreach ($routes as $pattern => $body) {
                if (Str::is($pattern, $key)) {
                    return Http::response(is_callable($body) ? $body($r) : $body);
                }
            }

            return null;
        });
    }

    private function site(string $created = '2026-11-20 09:00'): ClientSite
    {
        $client = Client::firstOrCreate(['name' => 'Acme Safaris']);
        $site = new ClientSite(['status' => 'active', 'plan_id' => MaintenancePlan::where('code', 'basic')->value('id')]);
        $site->forceFill([
            'client_id' => $client->id, 'url' => 'https://www.example.com', 'host' => 'www.example.com',
            'engine_website_id' => $this->web, 'created_at' => Carbon::parse($created, self::TZ),
        ])->save();

        return $site;
    }

    /** December's daily rows: 288 checks a day, three down on the 5th. */
    private function december(ClientSite $site): void
    {
        for ($d = 1; $d <= 31; $d++) {
            $down = $d === 5 ? 3 : 0;
            MonitorDaily::create([
                'client_site_id' => $site->id, 'monitor_id' => self::MON, 'kind' => 'http', 'day' => sprintf('2026-12-%02d', $d),
                'checks' => 288, 'up' => 288 - $down, 'degraded' => 0, 'down' => $down, 'downtime_minutes' => $down * 5,
                'latency_avg_ms' => 300, 'latency_p50_ms' => 250, 'latency_p95_ms' => 900,
            ]);
        }
    }

    private function check(string $at, string $outcome = 'up', ?int $ms = 300): array
    {
        return ['outcome' => $outcome, 'latency_ms' => $ms, 'checked_at' => Carbon::parse($at, self::TZ)->utc()->toIso8601String()];
    }

    /** A built December report, as on 1 January. */
    private function builtReport(): MonthlyReport
    {
        $site = $this->site();
        $this->december($site);
        $this->fake();
        $this->travelTo(Carbon::parse('2027-01-01 03:00', self::TZ));
        app(MonthlyReports::class)->startDue();
        $this->crawlDone = true;
        app(MonthlyReports::class)->advance();

        return MonthlyReport::sole();
    }

    public function test_the_rollup_counts_each_day_and_the_minutes_down(): void
    {
        $site = $this->site('2026-12-08 08:00');
        $this->travelTo(Carbon::parse('2026-12-10 12:00', self::TZ));
        $this->checkPages = [
            ['items' => [$this->check('2026-12-10 11:00'), $this->check('2026-12-09 10:15', 'up', 300)], 'next_cursor' => 'c2'],
            ['items' => [
                $this->check('2026-12-09 10:10', 'up', 400), $this->check('2026-12-09 10:05', 'down', null), $this->check('2026-12-09 10:00', 'up', 200),
                $this->check('2026-12-06 23:00'), // before the monitor's first day: paging stops here
            ], 'next_cursor' => 'c3'],
        ];
        $this->fake(['GET '.self::ORG."websites/{$this->web}/monitors" => [[
            'id' => self::MON, 'kind' => 'http', 'name' => 'Home page', 'interval_seconds' => 300, 'state' => 'up', 'created_at' => '2026-12-07T21:00:00Z',
        ]]]);

        $this->assertSame(['rows' => 2, 'errors' => 0], app(MonitorRollup::class)->run());

        $rows = MonitorDaily::orderBy('day')->get();
        $this->assertSame(['2026-12-08', '2026-12-09'], $rows->pluck('day')->all());
        $this->assertSame([0, 0], [$rows[0]->checks, $rows[0]->downtime_minutes]);
        $this->assertSame([4, 3, 1, 5, 300, 300], [$rows[1]->checks, $rows[1]->up, $rows[1]->down, $rows[1]->downtime_minutes, $rows[1]->latency_avg_ms, $rows[1]->latency_p50_ms]);
        Http::assertSent(fn (Request $r) => str_contains($r->url(), 'cursor=c2'));
        Http::assertNotSent(fn (Request $r) => str_contains($r->url(), 'cursor=c3'));

        // Run again the same day: nothing new.
        $this->assertSame(['rows' => 0, 'errors' => 0], app(MonitorRollup::class)->run());
    }

    public function test_reports_start_on_the_first_and_build_once_the_crawl_is_analysed(): void
    {
        $site = $this->site();
        $this->december($site);
        $this->fake();
        $reports = app(MonthlyReports::class);

        $this->travelTo(Carbon::parse('2027-01-01 01:30', self::TZ));
        $this->assertSame(0, $reports->startDue());
        $this->travelTo(Carbon::parse('2027-01-01 03:00', self::TZ));
        $this->assertSame(1, $reports->startDue());
        $this->assertSame(0, $reports->startDue());

        $r = MonthlyReport::sole();
        $this->assertSame(['2026-12', 'building', self::CRAWL, true], [$r->month, $r->status, $r->crawl_id, $r->automatic]);
        Http::assertNotSent(fn (Request $q) => $q->method() === 'PATCH'); // the stored crawl settings already say 500 pages

        // Still crawling: it waits.
        $this->assertSame(0, $reports->advance());
        $this->assertSame(0, $reports->notifyReady());

        $this->crawlDone = true;
        $this->assertSame(1, $reports->advance());
        $r->refresh();
        $this->assertSame('ready', $r->status);
        $this->assertNull($r->ready_notice_at);
        $m = $r->metrics;
        $this->assertSame(['2026-12-01', '2026-12-31', false], [$m['period']['from'], $m['period']['to'], $m['period']['partial']]);
        $this->assertSame([99.97, 8928, 15], [$m['uptime']['percent'], $m['uptime']['checks'], $m['uptime']['downtime_minutes']]);
        $this->assertSame([250, 900], [$m['response']['p50_ms'], $m['response']['p95_ms']]);
        $this->assertCount(1, $m['incidents']);
        $this->assertSame([15, true], [$m['incidents'][0]['minutes'], $m['incidents'][0]['outage']]);
        $this->assertSame([88, 'Good', 2, ['Pages without a title']], [$m['seo']['score'], $m['seo']['label'], $m['seo']['fixed_count'], $m['seo']['fixed']]);
        $this->assertCount(2, $m['seo']['top_fixes']);

        $v = MonthlyReportView::of($r);
        $this->assertStringContainsString('99.97%', $v->summary());
        $this->assertSame('Back to normal at 10:15', $v->incidentRows()[0]['done']);
        $this->assertSame('The website did not answer', $v->incidentRows()[0]['what']);

        // One "ready" e-mail for the month.
        $this->assertSame(1, $reports->notifyReady());
        $this->assertSame(0, $reports->notifyReady());
        $this->assertNotNull($r->fresh()->ready_notice_at);
        Http::assertSent(fn (Request $q) => str_contains($q->url(), 'api.resend.com') && $q['to'] === ['owner@example.com']
            && str_contains($q['subject'], 'December 2026') && str_contains($q['subject'], 'ready to review'));

        // Past the 3rd, missed months are not created any more.
        MonthlyReport::query()->delete();
        $this->travelTo(Carbon::parse('2027-01-04 09:00', self::TZ));
        $this->assertSame(0, $reports->startDue());
    }

    public function test_the_admin_previews_downloads_and_sends_a_report(): void
    {
        $r = $this->builtReport();
        $admin = User::factory()->admin()->create();

        $this->actingAs(User::factory()->create())->get('/admin/reports')->assertNotFound();
        $this->actingAs($admin)->get('/admin/reports?month=2026-12')->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Reports/Index')->has('reports', 1)->where('reports.0.status', 'ready')->where('reports.0.uptime', '99.97%'));
        $this->actingAs($admin)->get("/admin/reports/{$r->id}")->assertInertia(fn (Assert $p) => $p
            ->component('Admin/Reports/Show')->where('report.status', 'ready')->where('report.can_send', false)->where('report.recipients', []));

        $this->actingAs($admin)->get("/admin/reports/{$r->id}/preview")->assertOk()
            ->assertHeader('X-Frame-Options', 'SAMEORIGIN')->assertSee('example.com')->assertSee('Compress large images');
        $pdf = $this->actingAs($admin)->get("/admin/reports/{$r->id}/pdf?download=1")->assertOk()
            ->assertHeader('Content-Type', 'application/pdf')
            ->assertHeader('Content-Disposition', 'attachment; filename="website-report-example.com-2026-12.pdf"');
        $this->assertStringStartsWith('%PDF', $pdf->getContent());
        $this->actingAs($admin)->get('/admin/reports')->assertHeader('X-Frame-Options', 'DENY');

        $this->actingAs($admin)->put("/admin/reports/{$r->id}", ['work_notes' => 'Updated plugins.', 'next_notes' => 'Faster photos.'])->assertSessionHasNoErrors();
        $this->actingAs($admin)->get("/admin/reports/{$r->id}/preview")->assertSee('Updated plugins.');

        // No report address yet: nothing goes out.
        $this->actingAs($admin)->post("/admin/reports/{$r->id}/send")->assertSessionHasErrors('report');
        $this->assertSame('ready', $r->fresh()->status);

        $r->site->client->update(['report_emails' => ['boss@acme.test']]);
        $this->actingAs($admin)->post("/admin/reports/{$r->id}/send")->assertSessionHasNoErrors();
        $r->refresh();
        $this->assertSame(['sent', ['boss@acme.test']], [$r->status, $r->sent_to]);
        Http::assertSent(fn (Request $q) => str_contains($q->url(), 'api.resend.com') && $q['to'] === ['boss@acme.test']
            && $q['attachments'][0]['filename'] === 'website-report-example.com-2026-12.pdf'
            && str_starts_with(base64_decode($q['attachments'][0]['content']), '%PDF')
            && str_contains($q['html'], 'Updated plugins.'));

        // A sent report keeps its notes and numbers.
        $this->actingAs($admin)->put("/admin/reports/{$r->id}", ['work_notes' => 'Changed'])->assertSessionHasErrors('report');
        $this->actingAs($admin)->post("/admin/reports/{$r->id}/rebuild")->assertSessionHasErrors('report');
        $this->assertSame('Updated plugins.', $r->fresh()->work_notes);
    }

    public function test_build_now_reuses_a_recent_crawl_for_this_month_so_far(): void
    {
        $this->site('2026-12-10 08:00');
        $this->travelTo(Carbon::parse('2026-12-14 10:00', self::TZ));
        $this->crawls = [['id' => self::OLD_CRAWL, 'status' => 'completed', 'analysis' => ['score' => 80], 'created_at' => now()->subDay()->toIso8601String(), 'finished_at' => now()->subDay()->toIso8601String()]];
        $this->crawlDone = true;
        $this->fake(['GET '.self::ORG."websites/{$this->web}/monitors" => [[
            'id' => self::MON, 'kind' => 'http', 'name' => 'Home page', 'interval_seconds' => 300, 'state' => 'up', 'created_at' => '2026-12-10T05:00:00Z',
        ]]]);

        $res = $this->actingAs(User::factory()->admin()->create())->post('/admin/reports', ['site' => (string) ClientSite::sole()->id, 'month' => '2026-12']);

        $r = MonthlyReport::sole();
        $res->assertRedirect("/admin/reports/{$r->id}");
        $this->assertSame(['ready', self::OLD_CRAWL, false], [$r->status, $r->crawl_id, $r->automatic]);
        $this->assertNotNull($r->ready_notice_at);
        $this->assertTrue($r->metrics['period']['partial']);
        $this->assertSame(['2026-12-10', '2026-12-13'], [$r->metrics['period']['from'], $r->metrics['period']['to']]);
        Http::assertNotSent(fn (Request $q) => $q->method() === 'POST' && str_ends_with($q->url(), '/crawls'));
        // The roll-up caught up on the days since the monitor started.
        $this->assertSame(4, MonitorDaily::count());
    }
}
