<?php

namespace Tests\Unit;

use App\Support\ReportView;
use PHPUnit\Framework\TestCase;

class ReportViewPanelTest extends TestCase
{
    private function report(): array
    {
        return json_decode(file_get_contents(__DIR__.'/../Fixtures/report.json'), true);
    }

    public function test_panel_lists_each_result_beside_its_target(): void
    {
        $rows = collect((new ReportView($this->report()))->panel())->keyBy('key');

        $this->assertSame(['serious_pages', 'broken', 'redirects', 'p50', 'p90', 'not_in_sitemap', 'hidden', 'orphans', 'deep'], $rows->keys()->all());
        $this->assertSame('6 of 40', $rows['serious_pages']['display']);
        $this->assertSame(3, $rows['broken']['value']);
        $this->assertSame('high', $rows['broken']['flag']);
        // 6 redirects among 49 answered addresses.
        $this->assertSame(12.2, $rows['redirects']['value']);
        $this->assertSame('high', $rows['redirects']['flag']);
        $this->assertSame('ok', $rows['p50']['flag']);
        $this->assertSame('0.42 s', $rows['p50']['display']);
        $this->assertSame('high', $rows['p90']['flag']);
        $this->assertNull($rows['hidden']['flag'], 'Hidden pages have no target: noindex can be deliberate.');
        $this->assertSame('your choice', $rows['hidden']['target_label']);
    }

    public function test_panel_is_empty_before_any_page_is_analysed(): void
    {
        $r = $this->report();
        $r['basis']['crawl'] = null;

        $this->assertSame([], (new ReportView($r))->panel());
    }
}
