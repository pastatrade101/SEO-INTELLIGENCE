<?php

namespace Tests\Feature;

use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

class ResultsPageTest extends TestCase
{
    use RefreshDatabase;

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

    private function scan(string $status = 'done'): Scan
    {
        return Scan::create([
            'url' => 'https://example.com',
            'host' => 'example.com',
            'max_pages' => 100,
            'website_id' => '11111111-1111-1111-1111-111111111111',
            'crawl_id' => '22222222-2222-2222-2222-222222222222',
            'status' => $status,
        ]);
    }

    private function fakeEngine(): void
    {
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites/*/report/full' => Http::response(
                json_decode(file_get_contents(base_path('tests/Fixtures/report.json')), true)
            ),
        ]);
    }

    public function test_results_page_renders_the_report_with_the_lab_panel(): void
    {
        $this->fakeEngine();
        $scan = $this->scan();

        $this->get(route('scans.results', $scan))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->component('Results')
                ->where('scan.host', 'example.com')
                ->where('scan.links.quote', route('scans.quote', $scan))
                ->where('verdict.word', 'Needs work')
                ->where('newer', false)
                ->where('report.summary.pages_checked', 40)
                ->has('report.action_plan', 2)
                ->has('panel', 9)
                ->where('panel.0.key', 'serious_pages')
                ->where('panel.0.flag', 'high')
                ->where('panel.3.key', 'p50')
                ->where('panel.3.flag', 'ok')
                ->where('panel.4.key', 'p90')
                ->where('panel.4.flag', 'high')
                ->where('changes.total', 7)
                ->has('changes.groups', 2)
                ->has('glossary.HTTP status')
                ->has('severity_bar', 4));
    }

    public function test_pdf_download_asks_the_engine_for_a_branded_pdf_in_the_report_time_zone(): void
    {
        config([
            'seo.report.timezone' => 'Africa/Dar_es_Salaam',
            'seo.report.brand_name' => 'Pastory Joseph',
            'seo.report.brand_accent' => '#f7931a',
        ]);
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites/*/report/full*' => Http::response('%PDF-1.4 test', 200, ['Content-Type' => 'application/pdf']),
        ]);
        $scan = $this->scan();

        $res = $this->get(route('scans.download', [$scan, 'pdf']));
        $res->assertOk();
        $this->assertSame('application/pdf', $res->headers->get('Content-Type'));
        $this->assertStringContainsString('.pdf"', (string) $res->headers->get('Content-Disposition'));
        $this->assertStringStartsWith('%PDF', $res->getContent());
        Http::assertSent(fn ($request) => str_contains($request->url(), 'format=pdf')
            && str_contains($request->url(), 'tz=%2B03%3A00')
            && str_contains($request->url(), 'brand_name=Pastory')
            && ! str_contains($request->url(), 'details_url='));
    }

    public function test_unknown_download_formats_are_not_found(): void
    {
        $this->get(route('scans.download', [$this->scan(), 'docx']))->assertNotFound();
    }

    public function test_complete_evidence_download_is_available_only_directly_on_localhost(): void
    {
        $this->app['env'] = 'local';
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites/*/report/full*' => Http::response("finding_id,evidence\r\n1,example\r\n"),
        ]);
        $scan = $this->scan();
        $url = route('scans.download', [$scan, 'csv']);

        $this->get($url)->assertOk()->assertHeader('Content-Type', 'text/csv; charset=utf-8');
        $this->withServerVariables(['REMOTE_ADDR' => '192.0.2.1'])->get($url)->assertForbidden();
        $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1', 'HTTP_X_FORWARDED_FOR' => '192.0.2.1'])->get($url)->assertForbidden();
        $this->app['env'] = 'production';
        $this->withServerVariables(['REMOTE_ADDR' => '127.0.0.1', 'HTTP_X_FORWARDED_FOR' => ''])->get($url)->assertForbidden();
    }

    public function test_results_page_explains_when_the_engine_is_down(): void
    {
        Http::fake(['*' => Http::response([], 500)]);
        $scan = $this->scan();

        $this->get(route('scans.results', $scan))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->component('Unavailable')
                ->where('scan.id', $scan->id)
                ->has('message'));
    }

    public function test_a_running_check_shows_the_progress_page(): void
    {
        $scan = $this->scan('running');

        $this->get(route('scans.show', $scan))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->component('Progress')
                ->where('scan.links.status', route('scans.status', $scan))
                ->has('steps', 5)
                ->has('poll'));

        $this->get(route('scans.results', $scan))->assertRedirect(route('scans.show', $scan));
    }

    public function test_a_finished_check_goes_straight_to_its_results(): void
    {
        $scan = $this->scan();

        $this->get(route('scans.show', $scan))->assertRedirect(route('scans.results', $scan));
    }

    public function test_results_page_passes_health_and_offers_a_bigger_check(): void
    {
        $report = json_decode(file_get_contents(base_path('tests/Fixtures/report.json')), true);
        $report['health'] = [
            'score' => 72, 'band' => 'needs_improvement', 'label' => 'Needs improvement',
            'crawl_status' => 'partial', 'crawl_status_label' => 'Partial crawl',
            'crawl_note' => 'Stopped at the 100-page limit; about 544 of the 644 pages in the sitemap were not checked, so their problems are not counted.',
            'pages_checked' => 100, 'factors' => [], 'areas' => [], 'ceiling' => null, 'not_rechecked' => 0,
            'limitations' => [], 'method' => ['The score starts at 100.'], 'disclaimer' => 'Technical SEO Health is not a Google score.',
        ];
        $report['insights'] = ['caveats' => [], 'fixes' => [], 'tool_speed' => null, 'rerun' => [
            'text' => 'Check again with a 1,000-page limit.', 'current_limit' => 100, 'sitemap_urls' => 644, 'suggested_max_pages' => 1000,
        ]];
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites/*/report/full' => Http::response($report),
        ]);
        $scan = $this->scan();

        $this->get(route('scans.results', $scan))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page
                ->component('Results')
                ->where('report.health.score', 72)
                ->where('report.health.label', 'Needs improvement')
                ->where('report.health.crawl_status_label', 'Partial crawl')
                // Smallest configured limit that reaches the suggestion.
                ->where('again_limit', 2000));
    }

    public function test_no_bigger_check_is_offered_for_a_complete_crawl(): void
    {
        $this->fakeEngine();
        $this->get(route('scans.results', $this->scan()))
            ->assertOk()
            ->assertInertia(fn (Assert $page) => $page->where('again_limit', null));
    }
}
