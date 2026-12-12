import { router } from '@inertiajs/react';
import { Download, Printer, RotateCw, Send } from 'lucide-react';
import { useState } from 'react';
import Layout from '@/components/Layout';
import DetailTabs from '@/components/report/DetailTabs';
import FollowUp from '@/components/report/FollowUp';
import Interpretation from '@/components/report/Interpretation';
import Method from '@/components/report/Method';
import QuoteCTA, { QuoteBar, scrollToQuote } from '@/components/report/QuoteCTA';
import ResultsPanel from '@/components/report/ResultsPanel';
import TrendChart from '@/components/report/TrendChart';
import { Button } from '@/components/ui/button';
import { dateTime, num } from '@/lib/format';

function Meta({ label, children }) {
    return (
        <div className="min-w-0">
            <dt className="label-caps text-muted-foreground">{label}</dt>
            <dd className="mt-0.5 truncate text-sm">{children}</dd>
        </div>
    );
}

export default function Results({ scan, report, verdict, facts, panel, severity_bar, changes, glossary, newer }) {
    const host = report.website?.primary_domain || scan.host;
    const crawl = report.basis?.crawl;
    const items = report.action_plan ?? [];
    const [preselect, setPreselect] = useState(null);
    const quoteFor = (ruleId) => {
        setPreselect({ ruleId, at: Date.now() });
        scrollToQuote();
    };
    const actions = (
        <>
            <Button variant="outline" size="sm" onClick={() => window.print()}><Printer aria-hidden /> <span className="hidden sm:inline">Print</span></Button>
            <Button variant="outline" size="sm" asChild>
                <a href={scan.links.markdown}><Download aria-hidden /> <span className="hidden sm:inline">Download</span></a>
            </Button>
            <Button variant="outline" size="sm" onClick={() => router.post(scan.links.again)} title="Check again"><RotateCw aria-hidden /> <span className="hidden md:inline">Check again</span></Button>
            <Button size="sm" onClick={scrollToQuote}><Send aria-hidden /> Request a quote</Button>
        </>
    );

    return (
        <Layout title={`Report for ${host}`} actions={actions}>
            <dl className="mb-5 grid grid-cols-2 gap-4 rounded-lg border border-border bg-card px-4 py-3 md:grid-cols-4">
                <Meta label="Website"><span className="font-mono">{host}</span></Meta>
                <Meta label="Checked">{dateTime(crawl?.finished_at ?? scan.created_at)}</Meta>
                <Meta label="Sample">{num(report.summary.pages_checked)} pages · limit {num(scan.max_pages)}</Meta>
                <Meta label="Report">{report.basis?.complete ? 'Complete' : 'Partial'} · schema v{report.schema_version}</Meta>
            </dl>

            {newer && (
                <div role="status" className="mb-4 rounded-md border border-sev-low/30 bg-sev-low-bg px-4 py-2.5 text-sm text-sev-low">
                    A newer check of this site has finished since this one. The report below shows the latest results.
                </div>
            )}
            {report.basis && !report.basis.complete && (
                <div role="status" className="mb-4 rounded-md border border-sev-medium/30 bg-sev-medium-bg px-4 py-2.5 text-sm text-sev-medium">
                    This check did not cover the whole site, so some problems may be missing. The Method box lists why.
                </div>
            )}

            <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_360px]">
                <div className="min-w-0 space-y-6">
                    <ResultsPanel rows={panel} />
                    <FollowUp items={items} quickWins={report.quick_wins} host={host} onQuote={quoteFor} />
                </div>
                <aside className="space-y-6">
                    <Interpretation verdict={verdict} severityBar={severity_bar} share={report.summary.share_without_serious_issues} onQuote={scrollToQuote} />
                    <TrendChart trend={report.trend} />
                    <Method basis={report.basis} />
                </aside>
            </div>

            <div className="mt-6">
                <QuoteCTA scan={scan} host={host} verdict={verdict} summary={report.summary} items={items} preselect={preselect} />
            </div>

            <DetailTabs report={report} changes={changes} facts={facts} glossary={glossary} host={host} />
            <QuoteBar count={items.length} />
            <div className="h-16 lg:hidden no-print" aria-hidden />
        </Layout>
    );
}
