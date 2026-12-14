import { Check, Send } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import DataGrid from '@/components/DataGrid';
import SafeLink from '@/components/SafeLink';
import { KindBadge, SeverityBadge } from '@/components/Severity';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { SEVERITY_ORDER, effortLabel, kindLabel, num, plural } from '@/lib/format';
import { gain } from '@/lib/quote';

/** "Recommended follow-up": the ranked fix list, with the picked fix explained below. */
/** Plain lines for a later recheck and for related findings, from a finding's evidence. */
function exampleNotes(ev) {
    if (!ev) return [];
    const out = [];
    const r = ev.recheck;
    if (r) {
        const when = r.at ? ` (${new Date(r.at).toUTCString()})` : '';
        if (r.succeeded) out.push(`Failed during the crawl and succeeded on a later one-at-a-time recheck: ${r.result}${when}. The cause is not known.`);
        else out.push(`A later one-at-a-time recheck also did not work: ${r.result}${when}.`);
    }
    const rel = ev.related;
    if (rel?.related_links) out.push(`Related: ${num(rel.related_links)} of ${num(rel.of)} broken links here point to pages with their own issue (${(rel.rules ?? []).map((x) => x.rule_name).join(', ')}). Not a confirmed cause.`);
    else if (rel?.relation === 'same_failing_destination') out.push(`Related: this URL has its own "${rel.rule_name}" issue. Counted once in the score; not a confirmed cause.`);
    else if (rel?.relation === 'same_placeholder_response') out.push(`Related: possible placeholder page (${num(rel.group_size)} pages with the same template-only text). Not a confirmed cause.`);
    return out;
}

export default function FollowUp({ items, quickWins, host, onQuote, selectedRule }) {
    const [picked, setPicked] = useState(items[0]?.rule_id ?? null);
    const grid = useRef(null);
    useEffect(() => {
        if (!selectedRule?.id) return;
        setPicked(selectedRule.id);
        grid.current?.getRowNode(selectedRule.id)?.setSelected(true);
    }, [selectedRule]);
    const quick = useMemo(() => new Set((quickWins ?? []).map((q) => q.rule_id)), [quickWins]);
    const rows = useMemo(() => items.map((it, i) => ({ ...it, rank: i + 1 })), [items]);
    const sel = rows.find((r) => r.rule_id === picked) ?? rows[0];

    const columns = useMemo(
        () => [
            { field: 'rank', headerName: '#', width: 64, filter: false },
            {
                field: 'title', headerName: 'Fix', flex: 3, minWidth: 220,
                cellRenderer: (p) => (
                    <span className="flex items-center gap-2 overflow-hidden">
                        <span className="truncate">{p.value}</span>
                        <KindBadge classification={p.data.classification} />
                        {quick.has(p.data.rule_id) && <Badge variant="ok">Quick win</Badge>}
                    </span>
                ),
            },
            {
                field: 'severity', headerName: 'Severity', width: 120,
                comparator: (a, b) => SEVERITY_ORDER.indexOf(a) - SEVERITY_ORDER.indexOf(b),
                cellRenderer: (p) => <SeverityBadge severity={p.value} />,
            },
            { field: 'affected', headerName: 'Findings', type: 'numericColumn', width: 100, valueFormatter: (p) => num(p.value) },
            { colId: 'gain', headerName: 'What fixing gives you', flex: 2, minWidth: 200, valueGetter: (p) => gain(p.data.category).short, cellClass: 'text-primary' },
            { field: 'effort', headerName: 'Effort', width: 120, valueFormatter: (p) => effortLabel(p.value) },
        ],
        [quick],
    );

    if (!rows.length) {
        return (
            <Card>
                <CardHeader><CardTitle>Recommended follow-up</CardTitle></CardHeader>
                <p className="p-4 text-sm text-muted-foreground">Nothing to fix. No open issues were found.</p>
            </Card>
        );
    }

    return (
        <Card>
            <CardHeader>
                <CardTitle>Recommended follow-up</CardTitle>
                <CardDescription>Most useful first · pick a row for details</CardDescription>
            </CardHeader>
            <div className="hidden sm:block"><DataGrid
                height={Math.min(420, 36 + rows.length * 40 + 4)}
                rowData={rows}
                columnDefs={columns}
                getRowId={(p) => p.data.rule_id}
                rowSelection={{ mode: 'singleRow', checkboxes: false, enableClickSelection: true }}
                onGridReady={(e) => { grid.current = e.api; }}
                onFirstDataRendered={(e) => e.api.getRowNode(sel.rule_id)?.setSelected(true)}
                onSelectionChanged={(e) => {
                    const r = e.api.getSelectedRows()[0];
                    if (r) setPicked(r.rule_id);
                }}
                className="border-b border-hairline [&_.ag-root-wrapper]:rounded-none [&_.ag-root-wrapper]:border-0"
            /></div>
            <div className="sm:hidden border-b border-hairline p-4">
                <label htmlFor="mobile-fix" className="mb-2 block text-sm font-medium">Choose an issue to explore</label>
                <select id="mobile-fix" className="mobile-fix-select" value={sel?.rule_id ?? ''} onChange={(event) => setPicked(event.target.value)}>
                    {rows.map((row) => <option key={row.rule_id} value={row.rule_id}>{row.rank}. {row.title}</option>)}
                </select>
            </div>
            {sel && (
                <div className="space-y-3 p-4" aria-live="polite">
                    <div className="flex flex-wrap items-center gap-2">
                        <h3 className="text-base font-semibold">{sel.title}</h3>
                        <SeverityBadge severity={sel.severity} />
                        <KindBadge classification={sel.classification} />
                    </div>
                    <p className="text-xs text-muted-foreground">
                        {kindLabel(sel.classification)} · {effortLabel(sel.effort)} · {plural(sel.affected, 'finding', 'findings')}
                        {sel.regressions > 0 && ` · came back on ${plural(sel.regressions, 'page', 'pages')}`}
                    </p>
                    <p className="text-sm text-muted-foreground">{num(sel.observed_latest ?? 0)} observed in the latest check · {num(sel.not_rechecked ?? 0)} still open but not rechecked</p>
                    {(sel.not_rechecked ?? 0) > 0 && <p className="text-sm text-muted-foreground">Older findings need a successful recheck before they can be confirmed or marked fixed.</p>}
                    <div className="grid gap-4 md:grid-cols-2">
                        <div>
                            <p className="label-caps text-muted-foreground">What to do</p>
                            <p className="mt-1 text-sm">{sel.recommendation}</p>
                        </div>
                        <div>
                            <p className="label-caps text-muted-foreground">Why it matters</p>
                            <p className="mt-1 text-sm">{sel.impact}</p>
                        </div>
                    </div>
                    <div className="flex flex-col gap-3 rounded-md border border-primary/30 bg-accent p-3 sm:flex-row sm:items-center">
                        <div className="flex-1">
                            <p className="label-caps text-primary">What you gain by fixing it</p>
                            <p className="mt-1 flex gap-1.5 text-sm font-medium text-accent-foreground"><Check className="mt-0.5 size-4 shrink-0" aria-hidden />{gain(sel.category).short}</p>
                            <p className="mt-0.5 text-sm text-accent-foreground/90">{gain(sel.category).long}</p>
                        </div>
                        {onQuote && (
                            <Button className="shrink-0 no-print" onClick={() => onQuote(sel.rule_id)}><Send aria-hidden /> Get a quote for this fix</Button>
                        )}
                    </div>
                    {sel.shared_resources?.length > 0 && <div className="text-sm text-muted-foreground"><strong>Shared images to check:</strong> {sel.shared_resources.map((resource) => `${resource.url} (at least ${num(resource.pages)} pages)`).join('; ')}. Stylesheets were not checked, so this does not prove layout shift.</div>}
                    {sel.example_urls?.length > 0 && (
                        <div>
                            <p className="label-caps text-muted-foreground">Example pages</p>
                            <ul className="mt-1 space-y-1">
                                {sel.example_urls.map((u) => { const detail = sel.example_evidence?.find((example) => example.url === u); return <li key={u}><SafeLink url={u} host={host} />{detail && <p className="text-xs text-muted-foreground">{detail.observed_latest ? 'Observed in latest check' : 'Not rechecked'}{detail.last_observed_at && ` · last observed ${new Date(detail.last_observed_at).toUTCString()}`}{detail.latest_http_status && ` · latest HTTP ${detail.latest_http_status}`}{detail.cached_http_status && ` · reused cached HTTP ${detail.cached_http_status} content`}</p>}{exampleNotes(detail?.evidence).map((n) => <p key={n} className="text-xs text-muted-foreground">{n}</p>)}</li>; })}
                            </ul>
                        </div>
                    )}
                </div>
            )}
        </Card>
    );
}
