<?php

namespace Tests\Unit;

use App\Support\ReportView;
use App\Support\ScanProgress;
use PHPUnit\Framework\TestCase;

class ScanProgressTest extends TestCase
{
    /** @param array<string, mixed> $over */
    private function crawl(array $over = []): array
    {
        return $over + [
            'status' => 'running', 'stats' => [], 'analysis' => null, 'error' => null, 'stop_reason' => null,
            'pages_discovered' => 0, 'pages_crawled' => 0, 'pages_failed' => 0, 'pages_skipped' => 0,
        ];
    }

    public function test_queued_crawl_waits_for_a_worker(): void
    {
        $p = ScanProgress::from($this->crawl(['status' => 'queued']), [], 'example.com');
        $this->assertSame('running', $p['state']);
        $this->assertSame('current', $p['steps'][0]['state']);
        $this->assertStringContainsString('example.com', $p['headline']);
        $this->assertNull($p['steps'][2]['detail'], 'steps not reached yet have no detail');
    }

    public function test_page_step_reports_counts_and_moves_the_bar(): void
    {
        $p = ScanProgress::from($this->crawl([
            'stats' => ['setup_done' => true, 'robots_status' => 'fetched', 'sitemaps' => [['urls' => 40], ['urls' => 10]]],
            'pages_discovered' => 100, 'pages_crawled' => 50,
        ]), ['https://www.example.com/a?b=1'], 'example.com');

        $this->assertSame(['done', 'done', 'current', 'todo', 'todo'], array_column($p['steps'], 'state'));
        $this->assertSame(46, $p['percent']);
        $this->assertSame('Found robots.txt; 2 sitemap files listing 50 pages.', $p['steps'][1]['detail']);
        $this->assertSame(['/a?b=1'], $p['checking_now']);
    }

    public function test_completed_but_not_analysed_is_still_running(): void
    {
        $p = ScanProgress::from($this->crawl(['status' => 'completed', 'stats' => ['setup_done' => true]]), [], 'example.com');
        $this->assertSame('running', $p['state']);
        $this->assertSame('current', $p['steps'][4]['state']);
    }

    public function test_analysed_crawl_is_done(): void
    {
        $p = ScanProgress::from($this->crawl(['status' => 'completed', 'analysis' => ['findings' => []]]), [], 'example.com');
        $this->assertSame('done', $p['state']);
        $this->assertSame(100, $p['percent']);
    }

    public function test_failure_explains_robots_outage(): void
    {
        $p = ScanProgress::from($this->crawl(['status' => 'failed', 'stop_reason' => 'robots_unavailable']), [], 'example.com');
        $this->assertSame('failed', $p['state']);
        $this->assertStringContainsString('robots.txt', $p['error']);
    }

    public function test_paths_are_short_for_the_checked_site_only(): void
    {
        $this->assertSame('/', ReportView::path('https://www.example.com', 'example.com'));
        $this->assertSame('/blog/x', ReportView::path('https://example.com/blog/x', 'www.example.com'));
        $this->assertSame('/?q=1', ReportView::path('https://example.com?q=1', 'example.com'));
        $this->assertSame('other.org/page', ReportView::path('https://other.org/page', 'example.com'));
        $this->assertSame('mailto:a@b.c', ReportView::path('mailto:a@b.c', 'example.com'));
    }

    public function test_glossary_lists_only_terms_that_appear(): void
    {
        $g = ReportView::glossary('Canonical points to a URL that is not indexable');
        $this->assertArrayHasKey('Canonical', $g);
        $this->assertArrayHasKey('Indexable', $g);
        $this->assertArrayNotHasKey('hreflang', $g);
    }
}
