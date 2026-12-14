<?php

namespace App\Services;

use App\Models\MonthlyReport;
use App\Support\MonthlyReportView;
use Dompdf\Dompdf;
use Dompdf\Options;

/**
 * Draws a monthly report as an A4 PDF with dompdf, from the same Blade page
 * as the admin preview. No remote files: fonts come from public/fonts/report
 * and the charts are inline SVG.
 */
class ReportPdf
{
    public function html(MonthlyReport $r, bool $pdf = false): string
    {
        return view('reports.monthly', ['v' => MonthlyReportView::of($r), 'r' => $r, 'pdf' => $pdf])->render();
    }

    public function render(MonthlyReport $r): string
    {
        $cache = storage_path('framework/cache/dompdf');
        if (! is_dir($cache)) {
            mkdir($cache, 0775, true);
        }
        $dompdf = new Dompdf(new Options([
            'fontDir' => $cache,
            'fontCache' => $cache,
            'tempDir' => $cache,
            'chroot' => [public_path('fonts/report')],
            'isRemoteEnabled' => false,
            'isPhpEnabled' => false,
            'isJavascriptEnabled' => false,
            'defaultFont' => 'Plex',
            'defaultMediaType' => 'print',
            'dpi' => 96,
        ]));
        $dompdf->loadHtml($this->html($r, true));
        $dompdf->setPaper('A4');
        $dompdf->render();
        $v = MonthlyReportView::of($r);
        $dompdf->addInfo('Title', $v->domain().' · '.$v->monthLabel());
        $dompdf->addInfo('Author', $v->brand()['name']);

        return (string) $dompdf->output();
    }

    public static function filename(MonthlyReport $r): string
    {
        return 'website-report-'.preg_replace('/[^a-z0-9.-]+/', '-', strtolower(MonthlyReportView::of($r)->domain())).'-'.$r->month.'.pdf';
    }
}
