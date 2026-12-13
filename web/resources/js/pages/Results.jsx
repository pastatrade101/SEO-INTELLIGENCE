import { router, usePage } from '@inertiajs/react';
import { ArrowRight, BarChart3, ClipboardList, Download, FileSearch, Info, LayoutDashboard, Printer, RotateCw, Send, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import Layout from '@/components/Layout';
import DetailTabs from '@/components/report/DetailTabs';
import FollowUp from '@/components/report/FollowUp';
import { CrawlStatus, HealthCard, ReportNotes } from '@/components/report/HealthScore';
import Interpretation from '@/components/report/Interpretation';
import Method from '@/components/report/Method';
import PrintReport from '@/components/report/PrintReport';
import QuoteCTA from '@/components/report/QuoteCTA';
import ResultsPanel from '@/components/report/ResultsPanel';
import TrendChart from '@/components/report/TrendChart';
import { Button } from '@/components/ui/button';
import { dateTime, num } from '@/lib/format';
import { rememberCheck } from '@/lib/recentChecks';

const NAV = [
    { key: 'overview', label: 'Overview', icon: LayoutDashboard },
    { key: 'fixes', label: 'Recommended fixes', icon: ClipboardList },
    { key: 'details', label: 'Explore the data', icon: BarChart3 },
    { key: 'method', label: 'About this check', icon: Info },
];

function ReportSection({ active, children, label }) {
    return <section className={`report-view ${active ? 'is-active' : ''}`} aria-label={label}>{children}</section>;
}

export default function Results({ scan, report, verdict, facts, panel, severity_bar, changes, glossary, newer, again_limit }) {
    const host = report.website?.primary_domain || scan.host;
    const crawl = report.basis?.crawl;
    const items = report.all_issue_groups ?? report.action_plan ?? [];
    const carried = (report.all_issue_groups ?? []).reduce((total, item) => total + (item.not_rechecked ?? 0), 0);
    const { flash, errors } = usePage().props;
    const [section, setSection] = useState('overview');
    const [quoteOpen, setQuoteOpen] = useState(Boolean(flash?.quote_sent));
    const [preselect, setPreselect] = useState(null);
    const [selectedRule, setSelectedRule] = useState(null);
    const dialog = useRef(null);
    const changeSection = (next) => { setSection(next); window.scrollTo({ top: 0, behavior: 'auto' }); };
    const openRule = (id) => { setSelectedRule({ id, at: Date.now() }); changeSection('fixes'); };
    const checkAgain = (maxPages) => router.post(scan.links.again, maxPages ? { max_pages: maxPages } : {});
    const openQuote = (ruleId = null) => {
        setPreselect(ruleId ? { ruleId, at: Date.now() } : null);
        setQuoteOpen(true);
    };
    useEffect(() => {
        const h = report.health;
        rememberCheck({
            id: scan.id,
            host,
            url: scan.links.show,
            created_at: scan.created_at,
            delete_after: scan.delete_after,
            status: scan.status,
            pages_checked: report.summary?.pages_checked ?? null,
            verdict: verdict?.word ?? null,
            health_score: h?.score ?? null,
            health_label: h?.label ?? null,
            health_band: h?.band ?? null,
            crawl_status: h?.crawl_status ?? null,
        });
    }, [scan.id]);
    useEffect(() => {
        const element = dialog.current;
        if (!element) return;
        if (quoteOpen && !element.open) element.showModal();
        if (!quoteOpen && element.open) element.close();
    }, [quoteOpen]);

    const actions = (
        <>
            <Button variant="outline" size="sm" asChild><a href={scan.links.pdf} aria-label="Download PDF report"><Download aria-hidden /> <span className="hidden sm:inline">Download PDF</span></a></Button>
            {scan.links.csv && <Button variant="outline" size="sm" asChild><a href={scan.links.csv} aria-label="Download all stored findings as CSV" title="Evidence CSV"><Download aria-hidden /> <span className="hidden min-[1440px]:inline">Evidence CSV</span></a></Button>}
            <Button variant="outline" size="sm" onClick={() => window.print()} aria-label="Print report" title="Print"><Printer aria-hidden /> <span className="hidden min-[1440px]:inline">Print</span></Button>
            <Button variant="outline" size="sm" asChild><a href={scan.links.markdown} aria-label="Download Markdown report" title="Markdown"><Download aria-hidden /> <span className="hidden min-[1440px]:inline">Markdown</span></a></Button>
            <Button variant="outline" size="sm" onClick={() => checkAgain()} aria-label="Check again"><RotateCw aria-hidden /> <span className="hidden md:inline">Check again</span></Button>
            <Button size="sm" onClick={() => openQuote()}><Send aria-hidden /> <span>Request a quote</span></Button>
        </>
    );

    return (
        <Layout title={`Report for ${host}`} actions={actions} reportNav={NAV} activeSection={section} onSectionChange={changeSection}>
            <PrintReport scan={scan} report={report} verdict={verdict} host={host} newer={newer} />
            <div className="report-screen">
            <div className="report-heading">
                <div><p className="report-kicker">Website report</p><h1>{host}</h1><p>Checked {dateTime(crawl?.finished_at ?? scan.created_at)} <span aria-hidden>·</span> {num(report.summary.pages_checked)} pages</p>{scan.delete_after && <p className="report-expiry">Kept until {dateTime(scan.delete_after)}, then deleted from our server. Download the PDF to keep a copy.</p>}</div>
            </div>
            <CrawlStatus health={report.health} onDetails={() => changeSection('method')} />
            {report.basis?.crawl_activity?.rendering && report.basis.crawl_activity.rendering !== 'raw_html' && <div role="status" className="report-notice">{report.basis.crawl_activity.rendering}</div>}
            {carried > 0 && <div role="status" className="report-notice">{num(carried)} older findings remain open but could not be rechecked. They are not confirmed current or fixed.</div>}
            {newer && <div role="status" className="report-notice">A newer check of this site has finished. This report shows the latest results.</div>}
            {errors?.again && <div role="alert" className="report-notice">{errors.again}</div>}

            <ReportSection active={section === 'overview'} label="Overview">
                <div className="overview-layout">
                    <div className="overview-main">
                        <div className="overview-title"><div><h2>Your overview</h2><p>The most important things to know about this check.</p></div></div>
                        <HealthCard health={report.health} onFactor={openRule} />
                        <div className="overview-stats">
                            <div><span>Pages checked</span><strong>{num(report.summary.pages_checked)}</strong><small>of {num(scan.max_pages)} page limit</small></div>
                            <div><span>Pages needing attention</span><strong>{num(report.summary.pages_with_serious_issues)}</strong><small>with serious issues</small></div>
                            <div><span>Recommended fixes</span><strong>{num(items.length)}</strong><small>prioritised for your site</small></div>
                        </div>
                        <div className="overview-priorities"><div className="overview-priorities-heading"><div><h3>Where to start</h3><p>Review the fixes with the most potential impact.</p></div><button type="button" onClick={() => changeSection('fixes')}>View all <ArrowRight size={16} /></button></div>
                            {items.length ? <ol>{items.slice(0, 3).map((item, index) => <li key={item.rule_id}><span className="priority-number">{index + 1}</span><div><strong>{item.title}</strong><small>{num(item.observed_latest ?? 0)} observed · {num(item.not_rechecked ?? 0)} not rechecked</small></div><button type="button" onClick={() => openRule(item.rule_id)} aria-label={`View details for ${item.title}`}><ArrowRight size={17} /></button></li>)}</ol> : <p className="overview-empty">No open issues were found in this check.</p>}
                        </div>
                        <ReportNotes insights={report.insights} onRule={openRule} onAgain={checkAgain} againLimit={again_limit} />
                        <ResultsPanel rows={panel} />
                    </div>
                    <aside className="overview-aside"><Interpretation verdict={verdict} severityBar={severity_bar} share={report.summary.share_without_serious_issues} onQuote={() => openQuote()} /><TrendChart trend={report.trend} /></aside>
                </div>
            </ReportSection>
            <ReportSection active={section === 'fixes'} label="Recommended fixes">
                <div className="section-heading"><h2>Recommended fixes</h2><p>Pick an issue to see what to do and why it matters.</p></div>
                <FollowUp items={items} quickWins={report.quick_wins} host={host} onQuote={openQuote} selectedRule={selectedRule} />
            </ReportSection>
            <ReportSection active={section === 'details'} label="Explore the data">
                <div className="section-heading"><h2>Explore the data</h2><p>Look closer at issues, pages, links, and changes.</p></div>
                <DetailTabs report={report} changes={changes} facts={facts} glossary={glossary} host={host} />
            </ReportSection>
            <ReportSection active={section === 'method'} label="About this check">
                <div className="section-heading"><h2>About this check</h2><p>Understand what was checked and the limits of the report.</p></div>
                <div className="method-layout"><Method basis={report.basis} /><div className="method-note"><FileSearch size={22} /><h3>A foundation for better search</h3><p>This report highlights technical issues that may affect a website’s visibility. Search rankings also depend on content, relevance, and other factors.</p><a href="https://developers.google.com/search/docs/fundamentals/seo-starter-guide" target="_blank" rel="noreferrer">Read Google’s SEO guide <ArrowRight size={15} /></a></div></div>
            </ReportSection>

            <dialog ref={dialog} className="quote-dialog no-print" aria-label="Request a quote" onClose={() => setQuoteOpen(false)} onClick={(event) => { if (event.target === dialog.current) setQuoteOpen(false); }}>
                <button type="button" className="quote-dialog-close" onClick={() => setQuoteOpen(false)} aria-label="Close quote form"><X size={20} /></button>
                <QuoteCTA scan={scan} host={host} verdict={verdict} summary={report.summary} items={items} preselect={preselect} />
            </dialog>
            </div>
        </Layout>
    );
}
