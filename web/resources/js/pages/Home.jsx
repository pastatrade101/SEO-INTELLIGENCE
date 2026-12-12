import { router, useForm, usePage } from '@inertiajs/react';
import { ArrowRight, Loader2 } from 'lucide-react';
import { useMemo } from 'react';
import DataGrid from '@/components/DataGrid';
import Layout from '@/components/Layout';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { ago, dateTime, num } from '@/lib/format';

const CHECKS = [
    ['Broken pages and links', 'inside the site and to other sites'],
    ['Redirects', 'and links that take a detour'],
    ['Titles and descriptions', 'missing, too long or repeated'],
    ['Hidden pages', 'noindex tags and pages pointing elsewhere'],
    ['Language versions', 'and how they link to each other'],
    ['Sitemaps and robots.txt', ''],
    ['Headings, images and accessibility basics', ''],
    ['Response time', 'of every page'],
];

export function ResultTag({ status, verdict }) {
    if (status === 'running') return <Badge variant="default">Checking now…</Badge>;
    if (status === 'failed') return <Badge variant="high">Could not finish</Badge>;
    if (status === 'cancelled') return <Badge variant="default">Stopped</Badge>;
    const v = ['Healthy', 'Healthy, with small fixes'].includes(verdict) ? 'ok' : verdict === 'Mostly healthy' ? 'medium' : verdict ? 'high' : 'default';
    return <Badge variant={v}>{verdict ?? 'Done'}</Badge>;
}

export default function Home({ recent, limits }) {
    const { app } = usePage().props;
    const form = useForm({ url: '', max_pages: limits[0] });

    const submit = (e) => {
        e.preventDefault();
        form.post(app.start);
    };

    const columns = useMemo(
        () => [
            { field: 'host', headerName: 'Website', flex: 2, cellClass: 'font-mono', minWidth: 180 },
            { field: 'verdict', headerName: 'Result', flex: 1.4, minWidth: 170, cellRenderer: (p) => <ResultTag status={p.data.status} verdict={p.data.verdict} />, filter: false },
            { field: 'pages_checked', headerName: 'Pages', type: 'numericColumn', width: 110, valueFormatter: (p) => num(p.value) },
            { field: 'serious_issues', headerName: 'Serious issues', type: 'numericColumn', width: 140, valueFormatter: (p) => num(p.value) },
            { field: 'created_at', headerName: 'Started', width: 150, sort: 'desc', valueFormatter: (p) => ago(p.value), tooltipValueGetter: (p) => dateTime(p.value), filter: false },
        ],
        [],
    );

    return (
        <Layout title="Check a website">
            <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_360px]">
                <div className="space-y-6">
                    <Card>
                        <CardContent className="p-6 sm:p-8">
                            <h1 className="text-2xl font-semibold tracking-tight sm:text-3xl">Check any website's technical SEO</h1>
                            <p className="mt-2 max-w-2xl text-muted-foreground">
                                Type an address. SEO Check visits every page the way a search engine does, then tells you in plain words what's wrong and what to fix first.
                            </p>
                            <form onSubmit={submit} className="mt-6 flex flex-col gap-2 sm:flex-row" noValidate>
                                <label className="sr-only" htmlFor="url">Website address</label>
                                <Input
                                    id="url"
                                    type="text"
                                    inputMode="url"
                                    autoComplete="url"
                                    autoCapitalize="off"
                                    spellCheck={false}
                                    placeholder="example.com"
                                    value={form.data.url}
                                    onChange={(e) => form.setData('url', e.target.value)}
                                    aria-invalid={form.errors.url ? true : undefined}
                                    aria-describedby={form.errors.url ? 'url-error' : undefined}
                                    required
                                    autoFocus
                                    className="sm:flex-1"
                                />
                                <label className="sr-only" htmlFor="max_pages">How many pages to check</label>
                                <Select id="max_pages" value={form.data.max_pages} onChange={(e) => form.setData('max_pages', Number(e.target.value))} title="How many pages to check at most">
                                    {limits.map((n) => (
                                        <option key={n} value={n}>Up to {num(n)} pages</option>
                                    ))}
                                </Select>
                                <Button type="submit" size="lg" disabled={form.processing}>
                                    {form.processing ? <><Loader2 className="animate-spin" aria-hidden /> Looking up the site…</> : <>Start check <ArrowRight aria-hidden /></>}
                                </Button>
                            </form>
                            {form.errors.url && (
                                <p id="url-error" role="alert" className="mt-2 text-sm text-destructive">{form.errors.url}</p>
                            )}
                            <p className="mt-3 text-xs text-muted-foreground">
                                Only public websites. The check follows the site's robots.txt and visits pages gently, a few at a time.
                            </p>
                        </CardContent>
                    </Card>

                    <Card>
                        <CardHeader>
                            <CardTitle id="recent">Recent checks</CardTitle>
                        </CardHeader>
                        <CardContent className="p-0">
                            {recent.length === 0 ? (
                                <p className="p-4 text-sm text-muted-foreground">Nothing checked yet. Your checks will appear here.</p>
                            ) : (
                                <DataGrid
                                    height={Math.min(480, 40 + recent.length * 40 + 4)}
                                    rowData={recent}
                                    columnDefs={columns}
                                    getRowId={(p) => String(p.data.id)}
                                    onRowClicked={(e) => router.visit(e.data.url)}
                                    rowClass="cursor-pointer"
                                />
                            )}
                        </CardContent>
                    </Card>
                </div>

                <Card className="self-start">
                    <CardHeader>
                        <CardTitle>What is checked</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <ul className="space-y-2.5 text-sm">
                            {CHECKS.map(([b, rest]) => (
                                <li key={b} className="flex gap-2">
                                    <span className="mt-1.5 size-1.5 shrink-0 rounded-full bg-primary" aria-hidden />
                                    <span><b className="font-semibold">{b}</b>{rest && <span className="text-muted-foreground">, {rest}</span>}</span>
                                </li>
                            ))}
                        </ul>
                    </CardContent>
                </Card>
            </div>
        </Layout>
    );
}
