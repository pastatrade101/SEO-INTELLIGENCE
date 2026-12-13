import { dateTime, effortLabel, kindLabel, num, plural, safeHref, severityLabel } from '@/lib/format';

/** A complete, static action report for the browser's print / Save as PDF flow. */
export default function PrintReport({ scan, report, verdict, host, newer }) {
    const actions = report.action_plan ?? [];
    const crawl = report.basis?.crawl;
    const limitations = report.basis?.limitations ?? [];
    const quickWins = new Set((report.quick_wins ?? []).map((item) => item.rule_id));
    const date = dateTime(crawl?.finished_at ?? scan.created_at);

    return (
        <article className="print-only-report" aria-label="Printable SEO action report">
            <div className="pdf-watermark" aria-hidden="true"><img src="/brand/mark-simple.svg" alt="" /></div>
            <header className="pdf-header">
                <img src="/brand/logo-no-tagline.svg" alt="Pastory Joseph" />
                <div><strong>Website action report</strong><a href="https://pastatrade101.com">pastatrade101.com</a></div>
            </header>
            <footer className="pdf-footer"><span>SEO Check · Prepared by Pastory Joseph</span><a href="https://pastatrade101.com">pastatrade101.com</a></footer>

            <div className="pdf-document">
                <div className="pdf-cover">
                    <div className="pdf-kicker"><span /> SEO CHECK / WEBSITE REPORT</div>
                    <h1>Your website,<br /><span>your next steps.</span></h1>
                    <p className="pdf-lead">A practical guide to the issues found and the work that can improve your website’s technical foundation.</p>
                    <div className="pdf-site"><div><small>PREPARED FOR</small><strong>{host}</strong></div><div><small>CHECKED</small><strong>{date}</strong></div></div>
                </div>

                <section className="pdf-section pdf-summary">
                    <div className="pdf-section-heading"><div><span>01 / AT A GLANCE</span><h2>What we found</h2></div><div className="pdf-verdict">{verdict.word}</div></div>
                    <div className="pdf-summary-grid">
                        <div><span>Pages checked</span><strong>{num(report.summary?.pages_checked)}</strong><small>Up to {num(scan.max_pages)} pages</small></div>
                        <div><span>Pages needing attention</span><strong>{num(report.summary?.pages_with_serious_issues)}</strong><small>With serious issues</small></div>
                        <div><span>Kinds of issue found</span><strong>{num(report.action_plan_total ?? actions.length)}</strong><small>{(report.action_plan_total ?? actions.length) > actions.length ? `Top ${num(actions.length)} shown here` : 'Ranked by the check'}</small></div>
                    </div>
                    {report.health && (
                        <div className="pdf-health">
                            <div><small>TECHNICAL SEO HEALTH</small><strong>{report.health.score != null ? <>{report.health.score}<span>/100</span></> : 'No score'}</strong><em>{report.health.label}</em></div>
                            <div>
                                <p><b>{num(report.health.pages_checked)} pages checked · {report.health.crawl_status_label}.</b> {report.health.crawl_note}</p>
                                {report.health.factors?.length > 0 && <p><b>Main factors:</b> {report.health.factors.slice(0, 3).map((f) => f.title).join('; ')}.</p>}
                                <p className="pdf-health-fine">{report.health.disclaimer}</p>
                            </div>
                        </div>
                    )}
                    <div className="pdf-insight"><strong>What this means</strong>{(verdict.lines ?? []).map((line) => <p key={line}>{line}</p>)}</div>
                    {newer && <p className="pdf-notice">A newer check of this site has finished. This document shows the latest available report.</p>}
                    {report.basis && !report.basis.complete && <p className="pdf-notice">{report.insights?.rerun?.text ?? 'This was a partial check. Some issues may not appear; see the scope and limitations at the end.'}</p>}
                    {(report.insights?.caveats ?? []).map((c) => <p className="pdf-notice" key={c.rule_id}><b>Read with care: {c.title}.</b> {c.text}</p>)}
                </section>

                <section className="pdf-section pdf-actions">
                    <div className="pdf-section-heading"><div><span>02 / YOUR ACTION PLAN</span><h2>What to do next</h2></div><p>Outages and pages search engines cannot reach come first, then crawl and index problems, then on-page fixes. Quick fixes never jump ahead of an outage.{(report.action_plan_total ?? actions.length) > actions.length ? ` Showing ${num(actions.length)} of ${num(report.action_plan_total)}; the PDF download lists every issue.` : ''}</p></div>
                    {actions.length === 0 ? <p className="pdf-empty">No open issues were found in this check. Continue monitoring the site as it changes.</p> : actions.map((item, index) => (
                        <article className="pdf-action" key={item.rule_id ?? index}>
                            <div className="pdf-action-top"><div className="pdf-action-number">{String(index + 1).padStart(2, '0')}</div><div className="pdf-action-title"><h3>{item.title}</h3><p>{severityLabel(item.severity)} · {kindLabel(item.classification)} · {effortLabel(item.effort)}{quickWins.has(item.rule_id) ? ' · Quick win' : ''}</p></div><div className="pdf-affected"><strong>{num(item.affected)}</strong><span>{item.affected === 1 ? 'page affected' : 'pages affected'}</span></div></div>
                            <div className="pdf-action-detail"><div><h4>WHAT TO DO</h4><p>{item.recommendation || 'Review the affected pages and verify the issue before making changes.'}</p></div><div><h4>WHY IT MATTERS</h4><p>{item.impact || 'Review the affected pages to understand the impact on your website.'}</p></div></div>
                            {item.example_urls?.length > 0 && <div className="pdf-examples"><h4>EXAMPLE PAGES</h4><ul>{item.example_urls.slice(0, 4).map((url, i) => { const href = safeHref(url); return <li key={`${url}-${i}`}>{href ? <a href={href}>{url}</a> : <span>{url}</span>}</li>; })}</ul>{item.example_urls.length > 4 && <p>Showing 4 of {num(item.example_urls.length)} examples included in the report.</p>}</div>}
                        </article>
                    ))}
                </section>

                {(report.insights?.fixes ?? []).length > 0 && (
                    <section className="pdf-section pdf-fixes">
                        <div className="pdf-section-heading"><div><span>SPEED AND CRAWLING</span><h2>Practical fixes, biggest first</h2></div><p>Worked out from this check’s measurements.</p></div>
                        <ol>{report.insights.fixes.map((f) => <li key={f.title}><b>{f.title}</b><p>{f.text}</p></li>)}</ol>
                        {report.insights.tool_speed && <p className="pdf-health-fine">This check’s own speed: {report.insights.tool_speed}</p>}
                    </section>
                )}

                <section className="pdf-section pdf-method">
                    <div className="pdf-section-heading"><div><span>03 / ABOUT THIS CHECK</span><h2>Scope &amp; limitations</h2></div></div>
                    <p>{report.basis?.statement || 'This report is based on the pages observed during the check.'}</p>
                    {limitations.length > 0 && <ul>{limitations.map((item, i) => <li key={i}>{item}</li>)}</ul>}
                    {report.health?.method?.length > 0 && <><p><b>How the Technical SEO Health score works</b></p><ul>{report.health.method.map((line) => <li key={line}>{line}</li>)}</ul></>}
                    <p>Results describe what the check observed; they are not a guarantee of search rankings or traffic. Review inferred findings before acting.</p>
                </section>
                <section className="pdf-contact"><div><span>NEED A HAND?</span><h2>Let’s make your next move count.</h2><p>Discuss the findings and get help planning the work.</p></div><a href="https://pastatrade101.com">pastatrade101.com ↗</a></section>
            </div>
        </article>
    );
}
