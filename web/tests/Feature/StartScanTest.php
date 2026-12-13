<?php

namespace Tests\Feature;

use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Http;
use Tests\TestCase;

/**
 * The engine runs one crawl per site at a time and answers a second start
 * with the crawl already running. A visitor gets their own check, never
 * another visitor's.
 */
class StartScanTest extends TestCase
{
    use RefreshDatabase;

    /** A public IP address, so resolving the typed address needs no DNS lookup. */
    private const HOST = '93.184.215.14';

    private const BUSY = 'Someone else is checking 93.184.215.14 right now. Try again in a few minutes, when that check has finished.';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => 'org-1',
        ]);
    }

    /** The engine knows the site; it starts a new crawl, or answers 409 with the one running. */
    private function fakeEngine(?string $runningCrawlId = null): void
    {
        $website = ['id' => 'w-1', 'primary_domain' => self::HOST, 'crawl_config' => []];
        Http::preventStrayRequests();
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites?*' => Http::response(['items' => [$website]]),
            'engine.test/api/v1/orgs/org-1/websites/w-1' => Http::response($website),
            'engine.test/api/v1/orgs/org-1/websites/w-1/crawls' => $runningCrawlId === null
                ? Http::response(['id' => 'c-new', 'status' => 'queued'], 201)
                : Http::response(['error' => ['message' => 'A crawl is already running']], 409),
            'engine.test/api/v1/orgs/org-1/websites/w-1/crawls?*' => Http::response([
                'items' => [['id' => $runningCrawlId, 'status' => 'running']],
            ]),
        ]);
    }

    private function scan(string $crawlId, string $status = 'running'): Scan
    {
        return Scan::create([
            'url' => 'https://'.self::HOST,
            'host' => self::HOST,
            'max_pages' => 500,
            'website_id' => 'w-1',
            'crawl_id' => $crawlId,
            'status' => $status,
        ]);
    }

    public function test_starting_a_check_opens_it_and_remembers_it_as_the_visitors_own(): void
    {
        $this->fakeEngine();

        $response = $this->post('/scans', ['url' => self::HOST, 'max_pages' => 100]);

        $scan = Scan::sole();
        $this->assertSame(['c-new', 100], [$scan->crawl_id, $scan->max_pages]);
        $response->assertRedirect(route('scans.show', $scan))
            ->assertSessionHas('started_scans', [$scan->id]);
    }

    public function test_a_site_someone_else_is_checking_is_refused_instead_of_opening_their_check(): void
    {
        $theirs = $this->scan('c-running');
        $this->fakeEngine($theirs->crawl_id);

        $this->from('/')->post('/scans', ['url' => self::HOST, 'max_pages' => 100])
            ->assertRedirect('/')
            ->assertSessionHasErrors(['url' => self::BUSY]);
        $this->assertDatabaseCount('scans', 1);
    }

    public function test_starting_your_own_running_check_again_goes_back_to_it(): void
    {
        $mine = $this->scan('c-running');
        $this->fakeEngine($mine->crawl_id);

        $this->withSession(['started_scans' => [$mine->id]])
            ->post('/scans', ['url' => self::HOST, 'max_pages' => 100])
            ->assertRedirect(route('scans.show', $mine));
    }

    public function test_check_again_is_refused_while_someone_else_checks_the_site(): void
    {
        $old = $this->scan('c-old', 'done');
        $theirs = $this->scan('c-running');
        $this->fakeEngine($theirs->crawl_id);

        $this->from(route('scans.results', $old))->post(route('scans.again', $old))
            ->assertRedirect(route('scans.results', $old))
            ->assertSessionHasErrors(['again' => self::BUSY]);
        $this->assertDatabaseCount('scans', 2);
    }
}
