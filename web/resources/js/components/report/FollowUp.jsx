import { useMemo, useState } from 'react';
import DataGrid from '@/components/DataGrid';
import SafeLink from '@/components/SafeLink';
import { KindBadge, SeverityBadge } from '@/components/Severity';
import { Badge } from '@/components/ui/badge';
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { SEVERITY_ORDER, effortLabel, kindLabel, num, plural } from '@/lib/format';

/** "Recommended follow-up": the ranked fix list, with the picked fix explained below. */
export default function FollowUp({ items, quickWins, host }) {
    const [picked, setPicked] = useState(items[0]?.rule_id ?? null);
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
            { field: 'affected', headerName: 'Pages', type: 'numericColumn', width: 100, valueFormatter: (p) => num(p.value) },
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
            <DataGrid
                height={Math.min(420, 36 + rows.length * 40 + 4)}
                rowData={rows}
                columnDefs={columns}
                getRowId={(p) => p.data.rule_id}
                rowSelection={{ mode: 'singleRow', checkboxes: false, enableClickSelection: true }}
                onFirstDataRendered={(e) => e.api.getRowNode(sel.rule_id)?.setSelected(true)}
                onSelectionChanged={(e) => {
                    const r = e.api.getSelectedRows()[0];
                    if (r) setPicked(r.rule_id);
                }}
                className="border-b border-hairline [&_.ag-root-wrapper]:rounded-none [&_.ag-root-wrapper]:border-0"
            />
            {sel && (
                <div className="space-y-3 p-4" aria-live="polite">
                    <div className="flex flex-wrap items-center gap-2">
                        <h3 className="text-base font-semibold">{sel.title}</h3>
                        <SeverityBadge severity={sel.severity} />
                        <KindBadge classification={sel.classification} />
                    </div>
                    <p className="text-xs text-muted-foreground">
                        {kindLabel(sel.classification)} · {effortLabel(sel.effort)} · {plural(sel.affected, 'page', 'pages')}
                        {sel.regressions > 0 && ` · came back on ${plural(sel.regressions, 'page', 'pages')}`}
                    </p>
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
                    {sel.example_urls?.length > 0 && (
                        <div>
                            <p className="label-caps text-muted-foreground">Example pages</p>
                            <ul className="mt-1 space-y-1">
                                {sel.example_urls.map((u) => <li key={u}><SafeLink url={u} host={host} /></li>)}
                            </ul>
                        </div>
                    )}
                </div>
            )}
        </Card>
    );
}
