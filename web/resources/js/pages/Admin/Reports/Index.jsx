import { Link, router, useForm } from '@inertiajs/react';
import { ChevronRight, FilePlus2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import { Field } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Select } from '@/components/ui/select';
import { num, shortDate } from '@/lib/format';

export const REPORT_STATUS = {
    building: ['Building', 'default'],
    ready: ['Ready to review', 'medium'],
    sent: ['Sent', 'ok'],
    failed: ['Failed', 'high'],
};

export function ReportStatus({ status }) {
    const [label, variant] = REPORT_STATUS[status] ?? [status, 'default'];
    return <Badge variant={variant} className="whitespace-nowrap">{label}</Badge>;
}

function BuildDialog({ open, onClose, sites, monthOptions, store }) {
    const form = useForm({ site: 'all', month: monthOptions[1]?.value ?? monthOptions[0]?.value });
    const close = () => !form.processing && onClose();
    const submit = (e) => {
        e.preventDefault();
        form.post(store, { preserveState: true, onSuccess: onClose });
    };

    return (
        <Modal
            open={open}
            narrow
            onClose={close}
            onSubmit={submit}
            icon={FilePlus2}
            title="Build a report"
            description="Reports build by themselves on the 1st. Build one now to check a month, or to see this month so far."
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>{form.processing ? 'Building…' : 'Build'}</Button>
                </>
            }
        >
            <Field id="bd-site" label="Site" error={form.errors.site}>
                <Select id="bd-site" data-autofocus className="w-full" value={form.data.site} onChange={(e) => form.setData('site', e.target.value)}>
                    <option value="all">Every watched site</option>
                    {sites.map((s) => <option key={s.id} value={s.id}>{s.host} · {s.client}</option>)}
                </Select>
            </Field>
            <Field id="bd-month" label="Month" hint="A fresh SEO check runs unless one finished in the last 3 days." error={form.errors.month}>
                <Select id="bd-month" className="w-full" value={form.data.month} onChange={(e) => form.setData('month', e.target.value)}>
                    {monthOptions.map((m) => <option key={m.value} value={m.value}>{m.label}</option>)}
                </Select>
            </Field>
        </Modal>
    );
}

// Monthly client reports, one month at a time.
export default function ReportsIndex({ months, month, reports, sites, month_options, store, building }) {
    const [open, setOpen] = useState(false);
    // While a report waits for its SEO check, look again every 15 seconds.
    useEffect(() => {
        if (!building) return;
        const t = setInterval(() => router.reload({ only: ['reports', 'building', 'months'] }), 15000);
        return () => clearInterval(t);
    }, [building]);
    const pick = (m) => router.get(window.location.pathname, { month: m }, { preserveState: true, replace: true });
    const ready = reports.filter((r) => r.status === 'ready').length;

    return (
        <AdminLayout title="Monthly reports" active="reports">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Client sites</p>
                        <h1>Monthly reports</h1>
                    </div>
                    <div><Button onClick={() => setOpen(true)}><FilePlus2 aria-hidden />Build a report</Button></div>
                </div>
                <p className="mt-2">
                    On the 1st, every site on a plan gets a report for the month before, with a fresh SEO check. You get an e-mail when they are ready; add your notes, then send each one to its client.
                    {ready > 0 && <> <strong className="text-foreground">{num(ready)} ready to review.</strong></>}
                </p>
                {months.length > 1 && (
                    <div className="mt-3 flex flex-wrap gap-1.5 sm:gap-2" role="group" aria-label="Month">
                        {months.map((m) => (
                            <button key={m.value} type="button" onClick={() => pick(m.value)} aria-pressed={m.value === month} className={`rounded-full border px-3 py-1 text-xs sm:text-sm ${m.value === month ? 'border-foreground bg-foreground text-background' : 'border-border bg-card text-muted-foreground hover:text-foreground'}`}>
                                {m.label}
                            </button>
                        ))}
                    </div>
                )}
            </header>

            <Card>
                {reports.length === 0 ? (
                    <div className="flex flex-col items-start gap-3 px-5 py-8 text-sm text-muted-foreground">
                        No reports yet. This month's reports build by themselves on the 1st of next month. To see what one looks like now, build one for this month so far.
                        <Button variant="outline" onClick={() => setOpen(true)}><FilePlus2 aria-hidden />Build a report</Button>
                    </div>
                ) : (
                    <>
                        <ul className="md:hidden">
                            {reports.map((r) => (
                                <li key={r.id} className="border-b border-hairline last:border-0">
                                    <Link href={r.link} className="flex items-start gap-3 px-4 py-3.5">
                                        <span className="min-w-0 flex-1">
                                            <span className="flex items-center justify-between gap-2"><span className="truncate font-medium">{r.host}</span><ReportStatus status={r.status} /></span>
                                            <span className="block truncate text-xs text-muted-foreground">{r.client}{r.partial ? ' · month so far' : ''}</span>
                                            {r.uptime && <span className="mt-1.5 block text-xs">Uptime {r.uptime}{r.score != null && ` · SEO ${r.score}/100`}{r.incidents != null && ` · ${num(r.incidents)} incidents`}</span>}
                                        </span>
                                        <ChevronRight size={18} aria-hidden className="mt-1 shrink-0 text-muted-foreground" />
                                    </Link>
                                </li>
                            ))}
                        </ul>
                        <div className="hidden overflow-x-auto md:block">
                            <table className="w-full min-w-[720px] text-sm">
                                <thead className="text-left text-xs text-muted-foreground">
                                    <tr className="border-b border-hairline">
                                        <th scope="col" className="px-4 py-2.5 font-medium">Site</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Status</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Uptime</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">SEO Health</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Incidents</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Notes</th>
                                        <th scope="col" className="px-4 py-2.5"><span className="sr-only">Open</span></th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {reports.map((r) => (
                                        <tr key={r.id} className="cursor-pointer border-b border-hairline last:border-0 hover:bg-muted/40" onClick={() => router.visit(r.link)}>
                                            <td className="px-4 py-3"><Link href={r.link} className="font-medium hover:underline">{r.host}</Link><div className="text-xs text-muted-foreground">{r.client}{r.partial ? ' · month so far' : ''}</div></td>
                                            <td className="px-3 py-3"><ReportStatus status={r.status} />{r.sent_at && <div className="mt-1 text-xs text-muted-foreground">{shortDate(r.sent_at)}</div>}</td>
                                            <td className="px-3 py-3 tabular-nums">{r.uptime ?? '–'}</td>
                                            <td className="px-3 py-3 tabular-nums">{r.score != null ? `${r.score}/100` : '–'}</td>
                                            <td className="px-3 py-3 tabular-nums">{r.incidents != null ? num(r.incidents) : '–'}</td>
                                            <td className="px-3 py-3 text-muted-foreground">{r.has_notes ? 'Written' : r.status === 'sent' ? '–' : 'Not yet'}</td>
                                            <td className="px-4 py-3 text-right"><ChevronRight size={16} aria-hidden className="inline text-muted-foreground" /></td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    </>
                )}
            </Card>

            {open && <BuildDialog open onClose={() => setOpen(false)} sites={sites} monthOptions={month_options} store={store} />}
        </AdminLayout>
    );
}
