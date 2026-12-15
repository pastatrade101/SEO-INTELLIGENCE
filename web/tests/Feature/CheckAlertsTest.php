<?php

namespace Tests\Feature;

use App\Models\AppToken;
use App\Models\CheckLog;
use App\Models\Scan;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Tests\TestCase;

/**
 * Each check on the public page says what brings the visitor, is logged for
 * the owner (long after the report is deleted), announced on the owner's
 * phone through Makutano Connect, and listed in the phone app.
 */
class CheckAlertsTest extends TestCase
{
    use RefreshDatabase;

    /** A public IP address, so resolving the typed address needs no DNS lookup. */
    private const HOST = '93.184.215.14';

    private const WEBSITE = 'aaaaaaaa-0000-4000-8000-000000000001';

    private const CRAWL = 'cccccccc-0000-4000-8000-000000000001';

    private User $admin;

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => 'org-1',
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => 'connect-key'],
        ]);
        $this->admin = User::factory()->create(['is_admin' => true]);
        User::factory()->create(['is_admin' => false]);
        $website = ['id' => self::WEBSITE, 'primary_domain' => self::HOST, 'crawl_config' => []];
        Http::preventStrayRequests();
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites?*' => Http::response(['items' => [$website]]),
            'engine.test/api/v1/orgs/org-1/websites/'.self::WEBSITE => Http::response($website),
            'engine.test/api/v1/orgs/org-1/websites/'.self::WEBSITE.'/crawls' => fn () => Http::response(['id' => self::CRAWL.'-'.Scan::count(), 'status' => 'queued'], 201),
            'connect.test/api/v1/site-app/push' => Http::response(['success' => true, 'data' => ['devices' => 1, 'sent' => 1, 'pruned' => 0]]),
        ]);
    }

    /** @return list<Request> */
    private function pushes(): array
    {
        return collect(Http::recorded())->map(fn ($r) => $r[0])
            ->filter(fn (Request $r) => str_contains($r->url(), '/site-app/push'))->values()->all();
    }

    public function test_the_form_asks_what_brings_the_visitor_and_a_check_needs_an_answer(): void
    {
        $this->get('/')->assertInertia(fn ($page) => $page->component('Home')
            ->where('intents.0', ['key' => 'own_site', 'label' => 'Improve my own website'])
            ->has('intents', count(CheckLog::INTENTS)));

        $this->from('/')->post('/scans', ['url' => self::HOST])
            ->assertRedirect('/')->assertSessionHasErrors(['intent' => 'Choose what brings you here.']);
        $this->from('/')->post('/scans', ['url' => self::HOST, 'intent' => 'payroll'])
            ->assertSessionHasErrors(['intent' => 'Choose what brings you here.']);
        $this->assertSame([0, 0], [Scan::count(), CheckLog::count()]);
        $this->assertSame([], $this->pushes(), 'no check, no alert');
    }

    public function test_a_new_check_is_logged_and_announced_on_the_admins_phones(): void
    {
        $this->post('/scans', ['url' => self::HOST, 'max_pages' => 100, 'intent' => 'new_site', 'render_javascript' => true])
            ->assertRedirect();

        $scan = Scan::sole();
        $log = CheckLog::sole();
        $this->assertSame('new_site', $scan->intent);
        $this->assertSame([$scan->id, 'https://'.self::HOST, self::HOST, 'new_site', 100, true, false, 'running'],
            [$log->scan_id, $log->url, $log->host, $log->intent, $log->max_pages, $log->javascript, $log->again, $log->status]);

        [$push] = $this->pushes();
        $this->assertSame('enquiries', $push['topic']);
        $this->assertSame('New check: '.self::HOST, $push['title']);
        $this->assertSame('Planning a new website or a redesign · https://'.self::HOST, $push['body']);
        $this->assertSame(['type' => 'lead', 'id' => $log->id], $push['target']);
        $this->assertSame([(string) $this->admin->id], $push['siteUserIds'], 'admins only');
        $this->assertSame('seo-portal-push-check-'.$log->id, $push->header('Idempotency-Key')[0]);
        $this->assertSame('Bearer connect-key', $push->header('Authorization')[0]);
    }

    public function test_the_target_can_move_to_a_type_of_its_own_by_config(): void
    {
        config(['seo.check_alerts.target' => 'check']);
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'curious']);

        $this->assertSame('check', $this->pushes()[0]['target']['type']);
    }

    public function test_without_the_connect_key_or_with_alerts_off_the_check_is_still_logged(): void
    {
        config(['mailbox.connect.key' => null]);
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'competitor'])->assertRedirect();
        config(['mailbox.connect.key' => 'connect-key', 'seo.check_alerts.on' => false]);
        Scan::query()->update(['status' => 'done', 'finished_at' => now()]);
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'curious'])->assertRedirect();

        $this->assertSame(2, CheckLog::count());
        $this->assertSame([], $this->pushes());
    }

    public function test_a_failed_push_never_fails_the_visitors_check(): void
    {
        Http::fake(['connect.test/api/v1/site-app/push' => Http::response(['success' => false, 'error' => ['code' => 'invalid', 'message' => 'No.']], 422)]);

        $this->post('/scans', ['url' => self::HOST, 'intent' => 'own_site'])->assertRedirect(route('scans.show', Scan::sole()));
        $this->assertSame(1, CheckLog::count());
    }

    public function test_check_again_keeps_the_answer_and_says_so(): void
    {
        $old = Scan::create(['url' => 'https://'.self::HOST, 'host' => self::HOST, 'max_pages' => 100, 'website_id' => self::WEBSITE,
            'crawl_id' => 'cccccccc-0000-4000-8000-00000000000f', 'status' => 'done', 'finished_at' => now(), 'intent' => 'client_site']);

        $this->post(route('scans.again', $old))->assertRedirect();

        $log = CheckLog::sole();
        $this->assertSame(['client_site', true], [$log->intent, $log->again]);
        $this->assertSame('Again · Checking a client’s website · https://'.self::HOST, $this->pushes()[0]['body']);
    }

    public function test_the_log_follows_how_the_check_ends_and_outlives_it(): void
    {
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'own_site']);
        $scan = Scan::sole();

        $scan->update(['status' => 'done', 'verdict' => 'Mostly healthy', 'pages_checked' => 42, 'serious_issues' => 3, 'finished_at' => now()]);
        $scan->delete();

        $log = CheckLog::sole();
        $this->assertSame(['done', 'Mostly healthy', 42, 3], [$log->status, $log->verdict, $log->pages_checked, $log->serious_issues]);
        $this->assertNotNull($log->finished_at);
    }

    public function test_the_phone_app_lists_checks_newest_first_with_the_report_while_it_is_kept(): void
    {
        $token = AppToken::issue($this->admin, 'Phone')[1];
        $this->getJson('/api/checks')->assertStatus(401);

        $this->post('/scans', ['url' => self::HOST, 'max_pages' => 100, 'intent' => 'own_site']);
        $this->travel(1)->minutes();
        $kept = Scan::sole();
        $kept->update(['status' => 'done', 'verdict' => 'Healthy', 'pages_checked' => 9, 'finished_at' => now()]);
        $gone = CheckLog::create(['url' => 'https://old.example', 'host' => 'old.example', 'intent' => 'competitor', 'max_pages' => 500,
            'status' => 'done', 'verdict' => 'Needs work']);

        $res = $this->withToken($token)->getJson('/api/checks')->assertOk()
            ->assertJsonPath('data.pagination', ['page' => 1, 'totalPages' => 1, 'total' => 2])
            ->assertJsonPath('data.counts', ['today' => 2, 'week' => 2])
            ->assertJsonPath('data.intents.1.key', 'new_site')
            ->assertJsonPath('data.items.0.id', $gone->id)
            ->assertJsonPath('data.items.0.intent_label', 'Looking at a competitor')
            ->assertJsonPath('data.items.0.report', null)
            ->assertJsonPath('data.items.1.host', self::HOST)
            ->assertJsonPath('data.items.1.intent', 'own_site')
            ->assertJsonPath('data.items.1.status', 'done')
            ->assertJsonPath('data.items.1.verdict', 'Healthy')
            ->assertJsonPath('data.items.1.pages_checked', 9)
            ->assertJsonPath('data.items.1.report.url', route('scans.results', $kept))
            ->assertJsonPath('data.items.1.report.pdf', route('scans.download', [$kept, 'pdf']));
        $this->assertNotNull($res->json('data.items.1.report.kept_until'));

        $this->withToken($token)->getJson('/api/checks?q=old.ex')->assertJsonPath('data.pagination.total', 1);
        $this->withToken($token)->getJson('/api/checks?intent=own_site')->assertJsonPath('data.items.0.host', self::HOST);
        $this->withToken($token)->getJson('/api/checks?intent=payroll')->assertStatus(422);
        $this->withToken($token)->getJson('/api/checks/'.$gone->id)->assertOk()->assertJsonPath('data.host', 'old.example');
        $this->withToken($token)->getJson('/api/checks/not-a-check')->assertStatus(404)->assertJsonPath('errors.0.code', 'not_found');
        $this->withToken($token)->getJson('/api/auth/me')->assertJsonPath('data.permissions', ['mail.view', 'mail.send', 'checks.view']);
    }

    public function test_the_phone_learns_how_a_check_ended_after_its_visitor_left(): void
    {
        $token = AppToken::issue($this->admin, 'Phone')[1];
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'own_site']);
        $scan = Scan::sole();
        $log = CheckLog::sole();
        $ended = ['status' => 'failed', 'error' => 'Site refused', 'pages_discovered' => 1, 'pages_crawled' => 0, 'pages_failed' => 1, 'pages_skipped' => 0, 'stats' => ['setup_done' => true]];

        // First the engine is down, then it reports the end.
        $down = true;
        Http::fake(['engine.test/api/v1/orgs/org-1/crawls/*' => function () use (&$down, $ended) {
            return $down ? Http::response(['error' => ['message' => 'down']], 503) : Http::response($ended);
        }]);
        $this->withToken($token)->getJson('/api/checks/'.$log->id)->assertOk()->assertJsonPath('data.status', 'running');

        $down = false;
        $this->withToken($token)->getJson('/api/checks')->assertOk()->assertJsonPath('data.items.0.status', 'failed');
        $this->assertSame('failed', $scan->fresh()->status);
        $this->assertNotNull($log->fresh()->finished_at);
    }

    public function test_one_check_is_brought_up_to_date_when_the_phone_opens_it(): void
    {
        $token = AppToken::issue($this->admin, 'Phone')[1];
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'own_site']);
        $scan = Scan::sole();
        Http::fake(['engine.test/api/v1/orgs/org-1/crawls/'.$scan->crawl_id => Http::response(['status' => 'cancelled', 'pages_discovered' => 2, 'pages_crawled' => 1, 'pages_failed' => 0, 'pages_skipped' => 0, 'stats' => ['setup_done' => true]])]);

        $this->withToken($token)->getJson('/api/checks/'.CheckLog::sole()->id)->assertOk()
            ->assertJsonPath('data.status', 'cancelled')
            ->assertJsonPath('data.report.url', route('scans.results', $scan));
    }

    public function test_prune_asks_how_a_left_check_ended_before_deleting_it(): void
    {
        $this->post('/scans', ['url' => self::HOST, 'intent' => 'own_site']);
        $scan = Scan::sole();
        $this->travel(4)->hours();
        Http::fake([
            'engine.test/api/v1/orgs/org-1/crawls/'.$scan->crawl_id => Http::response(['status' => 'failed', 'error' => 'Timed out', 'pages_discovered' => 1, 'pages_crawled' => 0, 'pages_failed' => 1, 'pages_skipped' => 0, 'stats' => ['setup_done' => true]]),
            'engine.test/api/v1/orgs/org-1/websites/'.self::WEBSITE => Http::response(null, 204),
        ]);
        config(['seo.keep_hours' => 1]);
        $this->travel(2)->hours();

        $this->artisan('seo:prune')->assertSuccessful();
        $this->assertSame(0, Scan::count());
        $this->assertSame('failed', CheckLog::sole()->status, 'the log keeps the end the engine reported');
    }

    public function test_prune_removes_log_entries_older_than_the_keep_months(): void
    {
        $old = CheckLog::create(['url' => 'https://a.example', 'host' => 'a.example', 'max_pages' => 100]);
        $old->forceFill(['created_at' => now()->subMonths(13)])->save();
        CheckLog::create(['url' => 'https://b.example', 'host' => 'b.example', 'max_pages' => 100]);

        $this->artisan('seo:prune')->expectsOutputToContain('Removed 1 check log entries older than 12 months.')->assertSuccessful();
        $this->assertSame(['b.example'], CheckLog::pluck('host')->all());
    }
}
