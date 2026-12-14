<?php

namespace Tests\Feature;

use App\Models\QuoteRequest;
use App\Models\Scan;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** The admin lists every check and can stop or delete one. */
class AdminChecksTest extends TestCase
{
    use RefreshDatabase;

    private const ORG = 'engine.test/api/v1/orgs/org-1/';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => 'org-1',
            'seo.keep_hours' => 24,
        ]);
        $this->actingAs(User::factory()->admin()->create());
    }

    private function scan(string $host = 'example.com', string $status = 'done', ?string $website = null): Scan
    {
        return Scan::create([
            'url' => "https://$host", 'host' => $host, 'max_pages' => 100,
            'website_id' => $website ?? (string) Str::uuid(), 'crawl_id' => (string) Str::uuid(),
            'status' => $status, 'finished_at' => $status === 'running' ? null : now(),
        ]);
    }

    /** @param  array<string, mixed>  $routes */
    private function fakeEngine(array $routes): void
    {
        Http::preventStrayRequests();
        Http::fake(['engine.test/api/v1/auth/login' => Http::response(['token' => 't'])] + $routes);
    }

    /** The engine's view of a crawl that has ended this way. @return array<string, mixed> */
    private static function crawl(string $status): array
    {
        return ['status' => $status, 'pages_discovered' => 3, 'pages_crawled' => 3, 'pages_failed' => 0, 'pages_skipped' => 0, 'stats' => ['setup_done' => true]];
    }

    private function sent(string $method, string $suffix): int
    {
        return Http::recorded(fn (Request $r) => $r->method() === $method && str_ends_with($r->url(), $suffix))->count();
    }

    public function test_every_check_is_listed_with_its_links_and_can_be_searched(): void
    {
        $done = $this->scan('shop.example');
        $this->scan('blog.example', 'cancelled');

        $this->get('/admin/checks')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Checks')
            ->where('checks.total', 2)
            ->where('counts.done', 1)
            ->where('checks.rows.1.host', 'shop.example')
            ->where('checks.rows.1.links.report', route('scans.results', $done))
            ->where('checks.rows.1.links.pdf', route('scans.download', [$done, 'pdf']))
            ->where('checks.rows.1.kept_until', $done->keptUntil()->toIso8601String()));

        $this->get('/admin/checks?q=SHOP')->assertInertia(fn (Assert $page) => $page
            ->where('checks.total', 1)
            ->where('checks.rows.0.host', 'shop.example'));
        $this->get('/admin/checks?status=cancelled')->assertInertia(fn (Assert $page) => $page
            ->where('checks.rows.0.host', 'blog.example'));
    }

    public function test_a_running_check_is_stopped_on_the_engine(): void
    {
        $scan = $this->scan(status: 'running');
        $this->fakeEngine([
            self::ORG.'crawls/*/cancel' => Http::response(['status' => 'cancelled']),
            self::ORG.'crawls/*' => Http::response(self::crawl('running')),
        ]);

        $this->from('/admin/checks')->post(route('admin.checks.stop', $scan))
            ->assertRedirect('/admin/checks')
            ->assertSessionHas('notice', 'Stopped the check of example.com.');
        $this->assertSame(1, $this->sent('POST', "/crawls/$scan->crawl_id/cancel"));
        $this->assertSame('cancelled', $scan->fresh()->status);
        $this->assertNotNull($scan->fresh()->finished_at);
    }

    public function test_stopping_a_check_that_already_failed_saves_how_it_ended(): void
    {
        $scan = $this->scan(status: 'running');
        $this->fakeEngine([
            self::ORG.'crawls/*/cancel' => Http::response(['error' => ['message' => 'Crawl already finished']], 409),
            self::ORG.'crawls/*' => Http::response(self::crawl('failed') + ['error' => 'Site refused']),
        ]);

        $this->post(route('admin.checks.stop', $scan))
            ->assertSessionHas('notice', 'The check of example.com had already ended.');
        $this->assertSame('failed', $scan->fresh()->status);
    }

    public function test_deleting_the_last_check_of_a_site_deletes_the_engine_data_too(): void
    {
        $scan = $this->scan();
        $quote = QuoteRequest::create(['scan_id' => $scan->id, 'host' => 'example.com', 'name' => 'Asha', 'email' => 'asha@example.com', 'issues' => []]);
        $this->fakeEngine([self::ORG.'websites/*' => Http::response(null, 204)]);

        $this->delete(route('admin.checks.destroy', $scan))
            ->assertSessionHas('notice', 'Deleted the check of example.com and everything the engine stored for the site.');
        $this->assertModelMissing($scan);
        $this->assertSame(1, $this->sent('DELETE', "/websites/$scan->website_id"));
        // Quote requests are kept; they just lose the link to the report.
        $this->assertNull($quote->fresh()->scan_id);
    }

    public function test_deleting_one_of_several_checks_of_a_site_keeps_the_engine_data(): void
    {
        $site = (string) Str::uuid();
        $old = $this->scan(website: $site);
        $newer = $this->scan(website: $site);
        $this->fakeEngine([]);

        $this->delete(route('admin.checks.destroy', $old))
            ->assertSessionHas('notice', "Deleted the check of example.com. The site's engine data stays for its other check.");
        $this->assertModelMissing($old);
        $this->assertModelExists($newer);
        Http::assertNothingSent();
    }

    public function test_a_running_check_must_be_stopped_before_it_is_deleted(): void
    {
        $scan = $this->scan(status: 'running');
        $this->fakeEngine([]);

        $this->delete(route('admin.checks.destroy', $scan))
            ->assertSessionHasErrors(['check' => 'Stop the check of example.com before deleting it.']);
        $this->assertModelExists($scan);
        Http::assertNothingSent();
    }

    public function test_a_check_the_engine_is_still_finishing_is_kept(): void
    {
        $scan = $this->scan(status: 'cancelled');
        $this->fakeEngine([self::ORG.'websites/*' => Http::response(['error' => ['message' => 'busy']], 409)]);

        $this->delete(route('admin.checks.destroy', $scan))
            ->assertSessionHasErrors(['check' => 'The engine is still finishing example.com. Try again in a minute.']);
        $this->assertModelExists($scan);
    }

    public function test_the_overview_counts_checks_and_brings_running_ones_up_to_date(): void
    {
        $this->freezeTime();
        $this->scan('a.example');
        $left = $this->scan('b.example', 'running');
        $this->scan('c.example', 'running');
        QuoteRequest::create(['host' => 'a.example', 'name' => 'Asha', 'email' => 'asha@example.com', 'issues' => [], 'delivery' => 'failed']);
        // The visitor of b.example left; the engine says its check failed.
        $this->fakeEngine([
            self::ORG."crawls/$left->crawl_id" => Http::response(self::crawl('failed')),
            self::ORG.'crawls/*' => Http::response(self::crawl('running') + ['status' => 'running']),
        ]);

        $this->get('/admin')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Dashboard')
            ->where('stats.today', 3)
            ->where('stats.week', 3)
            ->where('stats.running', 1)
            ->where('stats.failed_week', 1)
            ->where('stats.kept', 3)
            ->where('stats.quotes_failed', 1)
            ->has('checks', 3)
            ->has('quotes', 1));
        $this->assertSame('failed', $left->fresh()->status);
    }

    public function test_the_overview_counts_outlive_deleted_checks(): void
    {
        $this->fakeEngine([self::ORG.'websites/*' => Http::response(null, 204)]);
        $scan = $this->scan();
        $this->delete(route('admin.checks.destroy', $scan));

        $this->get('/admin')->assertInertia(fn (Assert $page) => $page
            ->where('stats.today', 1)
            ->where('stats.kept', 0));
    }

    public function test_quote_requests_are_listed_with_their_e_mail_delivery(): void
    {
        $scan = $this->scan();
        QuoteRequest::create([
            'scan_id' => $scan->id, 'host' => 'example.com', 'name' => 'Asha', 'email' => 'asha@example.com',
            'issues' => [['rule_id' => 'r1', 'title' => 'Missing titles', 'affected' => 4]],
            'delivery' => 'failed', 'delivery_error' => 'Resend refused the key',
        ]);
        QuoteRequest::create(['host' => 'other.example', 'name' => 'Juma', 'email' => 'juma@example.com', 'issues' => [], 'delivery' => 'sent']);

        $this->get('/admin/quotes?delivery=failed')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Quotes')
            ->where('quotes.total', 1)
            ->where('counts.sent', 1)
            ->where('quotes.rows.0.name', 'Asha')
            ->where('quotes.rows.0.issues', ['Missing titles'])
            ->where('quotes.rows.0.delivery_error', 'Resend refused the key')
            ->where('quotes.rows.0.report', route('scans.results', $scan)));
    }
}
