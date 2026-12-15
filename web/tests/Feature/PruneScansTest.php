<?php

namespace Tests\Feature;

use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Checks are deleted, with the engine data for their sites, 24 hours after they finish. */
class PruneScansTest extends TestCase
{
    use RefreshDatabase;

    private const ENGINE = 'engine.test/api/v1/orgs/org-1/websites/';

    /** The engine's website ids (UUIDs) of the test sites. */
    private const SITES = [
        'site-a' => 'aaaaaaaa-0000-4000-8000-000000000001',
        'site-b' => 'bbbbbbbb-0000-4000-8000-000000000002',
    ];

    private const OLD_SITE = 'dddddddd-0000-4000-8000-000000000001';

    private const NEW_SITE = 'eeeeeeee-0000-4000-8000-000000000001';

    private const NEW_CRAWL = 'cccccccc-0000-4000-8000-000000000001';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => 'org-1',
            'seo.keep_hours' => 24,
            'seo.max_crawl_minutes' => 60,
        ]);
    }

    private function scan(string $site, string $status = 'done', bool $finished = true): Scan
    {
        return Scan::create([
            'url' => 'https://'.$site.'.example',
            'host' => $site.'.example',
            'max_pages' => 100,
            'website_id' => self::SITES[$site],
            'crawl_id' => (string) Str::uuid(),
            'status' => $status,
            'finished_at' => $finished ? now() : null,
        ]);
    }

    /** @param  array<int, mixed>  $deleteResponses */
    private function fakeEngine(array $deleteResponses = []): void
    {
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            self::ENGINE.'*' => $deleteResponses
                ? Http::sequence($deleteResponses)
                : Http::response(null, 204),
        ]);
    }

    private function deletesSentFor(string $site): int
    {
        return Http::recorded(fn (Request $r) => $r->method() === 'DELETE' && str_ends_with($r->url(), '/websites/'.self::SITES[$site]))->count();
    }

    public function test_checks_past_the_keep_time_are_deleted_with_the_engine_data(): void
    {
        $this->fakeEngine();
        config(['cache.default' => 'database']);
        $old = $this->scan('site-a');
        $sharedOld = $this->scan('site-b');
        $this->travel(20)->hours();
        $sharedFresh = $this->scan('site-b');
        $this->travel(5)->hours();
        DB::table('cache')->insert([
            ['key' => 'gone', 'value' => 'x', 'expiration' => time() - 10],
            ['key' => 'live', 'value' => 'x', 'expiration' => time() + 600],
        ]);

        $this->artisan('seo:prune')
            ->expectsOutputToContain('Deleted 1 checks of 1 sites; 0 sites still busy, 0 failed; 1 expired cache entries removed.')
            ->assertExitCode(0);

        $this->assertModelMissing($old);
        $this->assertSame(1, $this->deletesSentFor('site-a'));
        // site-b was checked again 5 hours ago, so both its checks stay.
        $this->assertModelExists($sharedOld);
        $this->assertModelExists($sharedFresh);
        $this->assertSame(0, $this->deletesSentFor('site-b'));
        $keys = DB::table('cache')->pluck('key')->all();
        $this->assertContains('live', $keys);
        $this->assertNotContains('gone', $keys);
    }

    public function test_a_check_still_running_on_the_engine_is_kept_and_tried_again(): void
    {
        $this->fakeEngine([Http::response(['error' => ['message' => 'busy']], 409), Http::response(null, 204)]);
        $scan = $this->scan('site-a');
        $this->travel(25)->hours();

        $this->artisan('seo:prune')->expectsOutputToContain('1 sites still busy')->assertExitCode(0);
        $this->assertModelExists($scan);

        $this->artisan('seo:prune')->expectsOutputToContain('Deleted 1 checks of 1 sites')->assertExitCode(0);
        $this->assertModelMissing($scan);
    }

    public function test_engine_data_already_gone_still_removes_the_check(): void
    {
        $this->fakeEngine([Http::response(['error' => ['message' => 'not found']], 404)]);
        $scan = $this->scan('site-a');
        $this->travel(25)->hours();

        $this->artisan('seo:prune')->assertExitCode(0);
        $this->assertModelMissing($scan);
    }

    public function test_an_engine_error_keeps_the_check_for_the_next_run(): void
    {
        $this->fakeEngine([Http::response(['error' => ['message' => 'down']], 500)]);
        $scan = $this->scan('site-a');
        $this->travel(25)->hours();

        $this->artisan('seo:prune')->expectsOutputToContain('1 failed')->assertExitCode(1);
        $this->assertModelExists($scan);
    }

    public function test_a_check_whose_end_was_never_seen_counts_from_its_start(): void
    {
        $this->fakeEngine();
        // The visitor left before the check finished, so this app never saw its end.
        $scan = $this->scan('site-a', 'running', finished: false);

        // 24 hours, plus the longest check (60 min) and 30 min for the analysis.
        $this->travel(25 * 60 + 29)->minutes();
        $this->artisan('seo:prune')->assertExitCode(0);
        $this->assertModelExists($scan);

        $this->travel(2)->minutes();
        $this->artisan('seo:prune')->assertExitCode(0);
        $this->assertModelMissing($scan);
    }

    public function test_deletion_can_be_turned_off(): void
    {
        Http::fake();
        config(['seo.keep_hours' => 0]);
        $scan = $this->scan('site-a');
        $this->travel(100)->hours();

        $this->artisan('seo:prune')->expectsOutputToContain('Deletion is off')->assertExitCode(0);
        $this->assertModelExists($scan);
        Http::assertNothingSent();
    }

    public function test_a_deleted_report_link_goes_home_and_says_why(): void
    {
        $missing = (string) Str::ulid();

        $this->get(route('scans.results', $missing))
            ->assertRedirect(route('home'))
            ->assertSessionHas('expired', strtolower($missing));
        $this->get(route('scans.download', [$missing, 'pdf']))->assertRedirect(route('home'));
        $this->getJson(route('scans.status', $missing))
            ->assertNotFound()
            ->assertJson(['message' => 'This check has been deleted.']);

        $this->withSession(['expired' => true])->get(route('home'))
            ->assertInertia(fn (Assert $page) => $page
                ->component('Home')
                ->where('flash.expired', true)
                ->where('app.keep_hours', 24));
    }

    public function test_results_say_when_the_report_will_be_deleted(): void
    {
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            self::ENGINE.'*/report/full' => Http::response(
                json_decode(file_get_contents(base_path('tests/Fixtures/report.json')), true)
            ),
        ]);
        $this->freezeSecond();
        $scan = $this->scan('site-a');

        $this->get(route('scans.results', $scan))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->where('scan.delete_after', now()->addHours(24)->toIso8601String()));
    }

    public function test_a_check_started_while_its_site_was_being_deleted_starts_afresh(): void
    {
        config(['seo.project_id' => 'project-1']);
        $deleted = false;
        Http::fake(function (Request $r) use (&$deleted) {
            $path = parse_url($r->url(), PHP_URL_PATH);
            $method = $r->method();

            return match (true) {
                $path === '/api/v1/auth/login' => Http::response(['token' => 't']),
                $method === 'GET' && $path === '/api/v1/orgs/org-1/websites' => Http::response(['items' => $deleted
                    ? []
                    : [['id' => self::OLD_SITE, 'primary_domain' => 'example.com', 'crawl_config' => []]]]),
                $method === 'PATCH' => Http::response(['id' => self::OLD_SITE]),
                // seo:prune deletes the old site between the two calls.
                $path === '/api/v1/orgs/org-1/websites/'.self::OLD_SITE.'/crawls' => (function () use (&$deleted) {
                    $deleted = true;

                    return Http::response(['error' => ['message' => 'not found']], 404);
                })(),
                $method === 'POST' && $path === '/api/v1/orgs/org-1/websites' => Http::response(['id' => self::NEW_SITE], 201),
                $path === '/api/v1/orgs/org-1/websites/'.self::NEW_SITE.'/environments' => Http::response(['id' => 'env'], 201),
                $path === '/api/v1/orgs/org-1/websites/'.self::NEW_SITE.'/crawls' => Http::response(['id' => self::NEW_CRAWL, 'status' => 'queued'], 202),
                default => Http::response(['error' => ['message' => "unexpected $method $path"]], 500),
            };
        });

        $this->post(route('scans.start'), ['url' => 'https://example.com', 'intent' => 'own_site'])
            ->assertRedirect()
            ->assertSessionHasNoErrors();
        $scan = Scan::sole();
        $this->assertSame(self::NEW_SITE, $scan->website_id);
        $this->assertSame(self::NEW_CRAWL, $scan->crawl_id);
    }
}
