import { useMemo } from 'react';
import AnswerReadiness from '@/components/report/AnswerReadiness';
import DataGrid from '@/components/DataGrid';
import EChart from '@/components/EChart';
import SafeLink from '@/components/SafeLink';
import { KindBadge, SeverityBadge } from '@/components/Severity';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { SEVERITY_ORDER, capitalise, dateTime, kindLabel, num, path, plural, seconds, statusClassLabel } from '@/lib/format';
import { cn } from '@/lib/utils';

const gridHeight = (n, max = 480) => Math.min(max, 36 + Math.max(n, 1) * 40 + 4);
const severitySort = (a, b) => SEVERITY_ORDER.indexOf(a) - SEVERITY_ORDER.indexOf(b);

function Empty({ children }) {
    return <p className="rounded-md border border-dashed border-border bg-card p-4 text-sm text-muted-foreground">{children}</p>;
}

/** A horizontal bar chart; returns a function of the theme's chart colours. */
function barOption(labels, values, tone = 'bar') {
    return (c) => ({
        grid: { left: 8, right: 40, top: 8, bottom: 8, containLabel: true },
        tooltip: { trigger: 'axis', axisPointer: { type: 'shadow' } },
        xAxis: { type: 'value', show: false },
        yAxis: { type: 'category', inverse: true, data: labels, axisTick: { show: false }, axisLine: { show: false }, axisLabel: { color: c.text } },
        series: [{ type: 'bar', data: values, barMaxWidth: 16, itemStyle: { color: c[tone], borderRadius: [0, 3, 3, 0] }, label: { show: true, position: 'right', color: c.strong, fontFamily: '"IBM Plex Mono", monospace' } }],
    });
}

// ------------------------------------------------------------------ issues

function AllIssues({ findings }) {
    const rows = useMemo(
        () => (findings?.by_category ?? []).flatMap((c) => c.rules.map((r) => ({ ...r, category: c.label }))),
        [findings],
    );
    const columns = useMemo(
        () => [
            { field: 'category', headerName: 'Area', width: 160, rowGroup: false },
            {
                field: 'title', headerName: 'Issue', flex: 3, minWidth: 220,
                cellRenderer: (p) => <span className="flex items-center gap-2 overflow-hidden"><span className="truncate">{p.value}</span><KindBadge classification={p.data.classification} /></span>,
            },
            { field: 'severity', headerName: 'Severity', width: 120, sort: 'asc', comparator: severitySort, cellRenderer: (p) => <SeverityBadge severity={p.value} /> },
            { field: 'classification', headerName: 'Kind', width: 210, valueFormatter: (p) => kindLabel(p.value) },
            { field: 'affected', headerName: 'Pages', type: 'numericColumn', width: 100, valueFormatter: (p) => num(p.value) },
        ],
        [],
    );
    if (!rows.length) return <Empty>No open issues.</Empty>;
    return (
        <>
            <DataGrid height={gridHeight(rows.length, 520)} rowData={rows} columnDefs={columns} getRowId={(p) => p.data.rule_id} />
            <p className="mt-2 text-xs text-muted-foreground">
                Issues marked <Badge variant="outline" className="border-dashed">Likely</Badge> are educated guesses to check by hand; <Badge variant="outline" className="border-dotted">Idea</Badge> marks ideas worth testing. Use the column filters to narrow the list.
            </p>
        </>
    );
}

// ----------------------------------------------------------------- changes

function Changes({ changes, host }) {
    if (!changes.groups.length) return <Empty>Nothing changed since the previous check.</Empty>;
    const tone = { opened: 'high', resolved: 'ok', regressed: 'medium' };
    return (
        <div className="space-y-2">
            {changes.shown < changes.total && (
                <p className="text-xs text-muted-foreground">Showing {num(changes.shown)} of {num(changes.total)} changes. The download has them all.</p>
            )}
            <ul className="divide-y divide-hairline rounded-lg border border-border bg-card">
                {changes.groups.map((g) => (
                    <li key={`${g.kind}-${g.title}`} className="flex flex-col gap-1 px-4 py-3 sm:flex-row sm:items-start sm:gap-4">
                        <div className="flex w-40 shrink-0 items-center gap-2">
                            <Badge variant={tone[g.kind] ?? 'default'}>{g.label}</Badge>
                            <SeverityBadge severity={g.severity} />
                        </div>
                        <div className="min-w-0 flex-1">
                            <p className="text-sm font-medium">{g.title}</p>
                            <p className="mt-0.5 truncate text-xs text-muted-foreground">
                                {plural(g.urls.length, 'page', 'pages')}: {g.urls.slice(0, 3).map((u) => path(u, host)).join(', ')}
                                {g.urls.length > 3 && ' …'}
                            </p>
                        </div>
                    </li>
                ))}
            </ul>
        </div>
    );
}

// ------------------------------------------------------------------- pages

function Pages({ pages, host }) {
    const columns = useMemo(
        () => [
            { field: 'url', headerName: 'Page', flex: 3, minWidth: 260, cellRenderer: (p) => <SafeLink url={p.value} host={host} />, valueFormatter: (p) => path(p.value, host) },
            { field: 'open_findings', headerName: 'Open issues', type: 'numericColumn', width: 130, sort: 'desc' },
            { field: 'critical', headerName: 'Urgent', type: 'numericColumn', width: 110 },
            { field: 'high', headerName: 'Serious', type: 'numericColumn', width: 110 },
        ],
        [host],
    );
    if (!pages?.length) return <Empty>No page has open issues.</Empty>;
    return (
        <>
            <p className="mb-2 text-sm text-muted-foreground">The pages with the most serious open issues, weighted by severity.</p>
            <DataGrid height={gridHeight(pages.length)} rowData={pages} columnDefs={columns} getRowId={(p) => p.data.page_id} />
        </>
    );
}

// ------------------------------------------------------------------- crawl

function Crawl({ coverage, facts, crawl }) {
    const statusOpt = useMemo(() => {
        const b = coverage?.status_classes ?? [];
        return barOption(b.map((x) => `${statusClassLabel(x.key)} (${x.key})`), b.map((x) => x.count));
    }, [coverage]);
    const depthOpt = useMemo(() => {
        const b = coverage?.depth ?? [];
        return barOption(b.map((x) => (x.key === '0' ? 'Start page' : `${x.key} click${x.key === '1' ? '' : 's'}`)), b.map((x) => x.count), 'barAlt');
    }, [coverage]);
    if (!coverage) return <Empty>No crawl data yet.</Empty>;
    const t = coverage.timing;
    const k = coverage.counts;
    return (
        <div className="grid gap-4 lg:grid-cols-2">
            <Card>
                <CardHeader><CardTitle>How pages answered</CardTitle></CardHeader>
                <div className="px-2 pb-2"><EChart option={statusOpt} height={Math.max(120, (coverage.status_classes.length) * 34 + 20)} label="Pages by answer" /></div>
            </Card>
            <Card>
                <CardHeader><CardTitle>Clicks from the start page</CardTitle></CardHeader>
                <div className="px-2 pb-2"><EChart option={depthOpt} height={Math.max(120, (coverage.depth.length) * 28 + 20)} label="Pages by click depth" /></div>
            </Card>
            <Card>
                <CardHeader><CardTitle>Key facts</CardTitle></CardHeader>
                <CardContent>
                    <dl className="grid grid-cols-2 gap-3 sm:grid-cols-3">
                        {facts.map((f) => (
                            <div key={f.label} className="rounded-md bg-muted px-3 py-2">
                                <dt className="text-xs text-muted-foreground">{f.label}</dt>
                                <dd className="font-mono text-lg font-semibold tabular-nums">{f.value}</dd>
                            </div>
                        ))}
                    </dl>
                </CardContent>
            </Card>
            <Card>
                <CardHeader><CardTitle>Details</CardTitle></CardHeader>
                <CardContent>
                    <dl className="grid grid-cols-[1fr_auto] gap-x-4 gap-y-1.5 text-sm">
                        <dt className="text-muted-foreground">Pages search engines may show</dt><dd className="font-mono">{num(k.indexable)}</dd>
                        <dt className="text-muted-foreground">Listed in the sitemap</dt><dd className="font-mono">{num(k.in_sitemap)}</dd>
                        <dt className="text-muted-foreground">Unchanged since last check</dt><dd className="font-mono">{num(k.not_modified)}</dd>
                        <dt className="text-muted-foreground">Changed since last check</dt><dd className="font-mono">{num(k.changed)}</dd>
                        <dt className="text-muted-foreground">Slowest page</dt><dd className="font-mono">{t.samples > 0 ? seconds(t.max_ms) : '–'}</dd>
                        <dt className="text-muted-foreground">Average words per page</dt><dd className="font-mono">{num(t.avg_words)}</dd>
                        {crawl?.stop_reason && <><dt className="text-muted-foreground">Why the check stopped</dt><dd>{capitalise(crawl.stop_reason.replaceAll('_', ' '))}</dd></>}
                    </dl>
                    {coverage.skipped?.length > 0 && (
                        <>
                            <p className="label-caps mt-4 text-muted-foreground">Skipped addresses</p>
                            <ul className="mt-1 space-y-0.5 text-sm">
                                {coverage.skipped.map((s) => <li key={s.key} className="flex justify-between"><span>{capitalise(s.key.replaceAll('_', ' '))}</span><span className="font-mono">{num(s.count)}</span></li>)}
                            </ul>
                        </>
                    )}
                </CardContent>
            </Card>
        </div>
    );
}

// ------------------------------------------------------------------- links

function Links({ links, host }) {
    const columns = useMemo(
        () => [
            { field: 'url', headerName: 'Page', flex: 3, minWidth: 240, cellRenderer: (p) => <SafeLink url={p.value} host={host} />, valueFormatter: (p) => path(p.value, host) },
            { field: 'pagerank', headerName: 'Link weight', width: 130, type: 'numericColumn', sort: 'desc', valueFormatter: (p) => (p.value * 100).toFixed(2) },
            { field: 'inlinks', headerName: 'Links in', type: 'numericColumn', width: 110, valueFormatter: (p) => num(p.value) },
            { field: 'depth', headerName: 'Clicks deep', type: 'numericColumn', width: 120 },
        ],
        [host],
    );
    return (
        <div className="space-y-4">
            <div className="grid gap-3 sm:grid-cols-2">
                <div className="rounded-lg border border-border bg-card p-4"><p className="text-xs text-muted-foreground">No incoming links found in crawled pages</p><p className="font-mono text-2xl font-semibold">{num(links.orphan_pages)}</p></div>
                <div className="rounded-lg border border-border bg-card p-4"><p className="text-xs text-muted-foreground">Pages more than 3 clicks deep</p><p className="font-mono text-2xl font-semibold">{num(links.deep_pages)}</p></div>
            </div>
            {links.top_pages?.length > 0 && (
                <div>
                    <p className="mb-2 text-sm text-muted-foreground">Pages that receive the most internal links. Link weight is a relative share within this site.</p>
                    <DataGrid height={gridHeight(links.top_pages.length, 440)} rowData={links.top_pages} columnDefs={columns} getRowId={(p) => p.data.page_id} />
                </div>
            )}
            {links.suggestions?.length > 0 && (
                <Card>
                    <CardHeader>
                        <CardTitle>Link ideas</CardTitle>
                        <CardDescription>Phrases already on your pages that could link to a related page</CardDescription>
                    </CardHeader>
                    <ul className="divide-y divide-hairline">
                        {links.suggestions.map((s, i) => (
                            <li key={s.id ?? i} className="px-4 py-3 text-sm">
                                <p>
                                    On <SafeLink url={s.source_url} host={host} />, link “<b className="font-semibold">{s.anchor_text}</b>” to <SafeLink url={s.target_url} host={host} />
                                </p>
                                {s.context && <p className="mt-1 text-xs text-muted-foreground">“{s.context}”</p>}
                            </li>
                        ))}
                    </ul>
                </Card>
            )}
        </div>
    );
}

// ------------------------------------------------------------------ search

function delta(cur, prev, fmt, betterLow = false) {
    if (cur === null || cur === undefined || prev === null || prev === undefined) return null;
    const d = cur - prev;
    if (d === 0) return <span className="text-muted-foreground">no change</span>;
    const good = betterLow ? d < 0 : d > 0;
    return <span className={good ? 'text-flag-ok' : 'text-flag-high'}>{d > 0 ? '+' : '−'}{fmt(Math.abs(d))}</span>;
}

function Search({ search, host }) {
    const cur = search.current;
    const prev = search.previous;
    const pct = (v) => (v === null || v === undefined ? '–' : `${(v * 100).toFixed(1)}%`);
    const pos = (v) => (v === null || v === undefined ? '–' : v.toFixed(1));
    const tiles = [
        ['Clicks', num(cur.clicks), delta(cur.clicks, prev.clicks, num)],
        ['Impressions', num(cur.impressions), delta(cur.impressions, prev.impressions, num)],
        ['Click rate', pct(cur.ctr), delta(cur.ctr, prev.ctr, (v) => `${(v * 100).toFixed(1)} pts`)],
        ['Average position', pos(cur.position), delta(cur.position, prev.position, (v) => v.toFixed(1), true)],
    ];
    const columns = [
        { field: 'title', headerName: 'Opportunity', flex: 3, minWidth: 240 },
        { field: 'page', headerName: 'Page', flex: 2, minWidth: 160, valueFormatter: (p) => (p.value ? path(p.value, host) : '–') },
        { field: 'query', headerName: 'Search term', flex: 1.5, minWidth: 140, valueFormatter: (p) => p.value ?? '–' },
        { field: 'score', headerName: 'Estimate', width: 120, type: 'numericColumn', sort: 'desc', valueFormatter: (p) => p.value?.toFixed(1), headerTooltip: 'A relative weight, not a forecast' },
    ];
    return (
        <div className="space-y-4">
            <p className="text-sm text-muted-foreground">
                Observed Google data from {search.source} for {search.period_start} to {search.period_end}, compared with {search.previous_start} to {search.previous_end}.
            </p>
            <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
                {tiles.map(([label, value, d]) => (
                    <div key={label} className="rounded-lg border border-border bg-card p-4">
                        <p className="text-xs text-muted-foreground">{label}</p>
                        <p className="font-mono text-2xl font-semibold tabular-nums">{value}</p>
                        <p className="text-xs">{d}</p>
                    </div>
                ))}
            </div>
            {search.opportunities?.length > 0 && (
                <div>
                    <DataGrid height={gridHeight(search.opportunities.length)} rowData={search.opportunities} columnDefs={columns} getRowId={(p) => String(p.data.id)} />
                    <p className="mt-2 text-xs text-muted-foreground">Estimates are relative weights for ordering the list, not forecasts of traffic.</p>
                </div>
            )}
            {search.notes?.length > 0 && (
                <ul className="list-disc space-y-1 pl-5 text-xs text-muted-foreground">{search.notes.map((n) => <li key={n}>{n}</li>)}</ul>
            )}
        </div>
    );
}

// ------------------------------------------------------------------ alerts

function Alerts({ monitoring }) {
    const { monitors = [], incidents = [] } = monitoring ?? {};
    if (!monitors.length && !incidents.length) return <Empty>No uptime monitors are set up for this site.</Empty>;
    const stateTone = (s) => (s === 'up' ? 'ok' : s === 'down' ? 'high' : 'default');
    return (
        <div className="grid gap-4 lg:grid-cols-2">
            <Card>
                <CardHeader><CardTitle>Monitors</CardTitle></CardHeader>
                <ul className="divide-y divide-hairline">
                    {monitors.map((m) => (
                        <li key={m.id ?? m.name} className="flex items-center gap-3 px-4 py-3 text-sm">
                            <Badge variant={stateTone(m.state)}>{m.state}</Badge>
                            <div className="min-w-0 flex-1">
                                <p className="font-medium">{m.name}</p>
                                <p className="truncate font-mono text-xs text-muted-foreground">{m.target}</p>
                            </div>
                            <div className="text-right text-xs">
                                <p className="font-mono">{m.up_ratio_30d === null ? '–' : `${(m.up_ratio_30d * 100).toFixed(2)}% up`}</p>
                                <p className="text-muted-foreground">{num(m.checks_30d)} checks in 30 days</p>
                            </div>
                        </li>
                    ))}
                </ul>
            </Card>
            <Card>
                <CardHeader><CardTitle>Incidents</CardTitle><CardDescription>Open, or closed in the last 30 days</CardDescription></CardHeader>
                {incidents.length === 0 ? (
                    <p className="p-4 text-sm text-muted-foreground">None.</p>
                ) : (
                    <ul className="divide-y divide-hairline">
                        {incidents.map((i) => (
                            <li key={i.id} className="px-4 py-3 text-sm">
                                <div className="flex items-center gap-2"><SeverityBadge severity={i.severity} /><span className="font-medium">{i.title}</span></div>
                                <p className="mt-0.5 text-xs text-muted-foreground">Opened {dateTime(i.opened_at)}{i.resolved_at ? ` · resolved ${dateTime(i.resolved_at)}` : ' · still open'}</p>
                            </li>
                        ))}
                    </ul>
                )}
            </Card>
        </div>
    );
}

// ------------------------------------------------------------------- about

function About({ basis, glossary }) {
    const terms = Object.entries(glossary ?? {});
    return (
        <div className="grid gap-4 lg:grid-cols-2">
            <Card>
                <CardHeader><CardTitle>How to read this report</CardTitle></CardHeader>
                <CardContent className="space-y-2 text-sm">
                    <p>{basis.statement}</p>
                    <p><b className="font-semibold">Results</b> lists each measurement beside SEO Check's healthy range. An <Badge variant="high">H</Badge> flag means the value is above that range. The ranges are rules of thumb, not Google rules.</p>
                    <p><b className="font-semibold">Urgent and serious</b> issues usually stop pages from being found or shown. Moderate and minor ones are worth fixing when you can.</p>
                    <p>Issues marked <i>Likely</i> or <i>Idea</i> are educated guesses. Check them by hand before acting.</p>
                    {!basis.complete && <p className="text-flag-high">This check did not cover the whole site. See the limitations.</p>}
                    {basis.limitations?.length > 0 && (
                        <ul className="list-disc space-y-1 pl-5 text-muted-foreground">{basis.limitations.map((l) => <li key={l}>{l}</li>)}</ul>
                    )}
                </CardContent>
            </Card>
            <Card>
                <CardHeader><CardTitle>Words used in this report</CardTitle></CardHeader>
                <CardContent>
                    {terms.length === 0 ? (
                        <p className="text-sm text-muted-foreground">No special terms in this report.</p>
                    ) : (
                        <dl className="space-y-2 text-sm">
                            {terms.map(([t, d]) => (
                                <div key={t}><dt className="font-semibold">{t}</dt><dd className="text-muted-foreground">{d}</dd></div>
                            ))}
                        </dl>
                    )}
                </CardContent>
            </Card>
        </div>
    );
}

// --------------------------------------------------------------------- tabs

export default function DetailTabs({ report, changes, facts, glossary, host }) {
    const issueCount = (report.findings?.by_category ?? []).reduce((a, c) => a + c.rules.length, 0);
    const tabs = [
        ['issues', `All issues (${num(issueCount)})`, <AllIssues findings={report.findings} />],
        ['changes', `Changes (${num(changes.total)})`, <Changes changes={changes} host={host} />],
        ['pages', 'Pages', <Pages pages={report.worst_pages} host={host} />],
        ['crawl', 'Crawl', <Crawl coverage={report.coverage} facts={facts} crawl={report.basis?.crawl} />],
        ['links', 'Links', <Links links={report.link_structure ?? {}} host={host} />],
        report.search && ['search', 'Search', <Search search={report.search} host={host} />],
        ['ai', 'AI Answer Readiness', <AnswerReadiness data={report.answer_readiness} host={host} />],
        ['alerts', report.summary.active_incidents > 0 ? `Alerts (${report.summary.active_incidents})` : 'Alerts', <Alerts monitoring={report.monitoring} />],
        ['about', 'About', <About basis={report.basis} glossary={glossary} />],
    ].filter(Boolean);

    return (
        <Tabs defaultValue="issues" className="mt-6">
            <TabsList aria-label="Report sections" className={cn('no-print')}>
                {tabs.map(([k, label]) => <TabsTrigger key={k} value={k}>{label}</TabsTrigger>)}
            </TabsList>
            {tabs.map(([k, , body]) => <TabsContent key={k} value={k}>{body}</TabsContent>)}
        </Tabs>
    );
}
