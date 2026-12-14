import { Link, router, useForm } from '@inertiajs/react';
import { ArrowLeft, Download, RefreshCw, Send, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field } from '@/components/admin/FormBits';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Textarea } from '@/components/ui/textarea';
import { dateTime, num } from '@/lib/format';
import { ReportStatus } from './Index';

// One monthly report: the preview (the same page the PDF is drawn from),
// the admin's notes, and Send to the client's report addresses.
export default function ReportShow({ report, urls }) {
    const [sending, setSending] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [busy, setBusy] = useState(false);
    const [rebuilding, setRebuilding] = useState(false);
    const frame = useRef(null);
    const sent = report.status === 'sent';
    const notes = useForm({ work_notes: report.work_notes, next_notes: report.next_notes });

    useEffect(() => {
        if (report.status !== 'building') return;
        const t = setInterval(() => router.reload({ only: ['report', 'urls'] }), 15000);
        return () => clearInterval(t);
    }, [report.status]);

    const save = (e) => {
        e.preventDefault();
        notes.put(urls.update, {
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => { notes.setDefaults(); frame.current?.contentWindow?.location.reload(); },
        });
    };

    return (
        <AdminLayout title={`${report.host} · ${report.month_label}`} active="reports">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker"><Link href={urls.index} className="inline-flex items-center gap-1"><ArrowLeft size={14} aria-hidden />Monthly reports</Link></p>
                        <h1>{report.host}</h1>
                    </div>
                    <div>
                        {urls.pdf && <Button asChild variant="outline" className="hidden sm:inline-flex"><a href={`${urls.pdf}?download=1`}><Download aria-hidden />PDF</a></Button>}
                        {!sent && <Button disabled={!report.can_send || notes.isDirty} onClick={() => setSending(true)}><Send aria-hidden />Send to client</Button>}
                    </div>
                </div>
                <p className="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1">
                    <ReportStatus status={report.status} />
                    <span>{report.month_label}{report.partial ? ' so far' : ''} · <Link href={report.site_link} className="hover:underline">{report.client}</Link></span>
                </p>
            </header>

            {report.status === 'building' && (
                <div role="status" className="report-notice border-border bg-muted/60 text-foreground">
                    Building: the SEO check {report.crawl?.found > 0 ? `has checked ${num(report.crawl.pages)} of ${num(report.crawl.found)} pages found` : 'is starting'}. This page updates by itself; the report is ready when the check is analysed.
                </div>
            )}
            {report.status === 'failed' && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">The report could not be built: {report.error}</div>}
            {report.status === 'ready' && report.error && <div role="status" className="report-notice border-border bg-muted/60 text-foreground">{report.error} The report was built without a new SEO score.</div>}

            <div className="grid items-start gap-[18px] lg:grid-cols-[minmax(0,1fr)_340px]">
                <div className="order-2 lg:order-1">
                    {urls.preview ? (
                        <Card className="overflow-hidden p-0">
                            <iframe ref={frame} src={urls.preview} title={`Preview of the ${report.month_label} report`} className="block h-[78vh] min-h-[560px] w-full bg-[#e7e4dd]" />
                        </Card>
                    ) : (
                        <Card><p className="px-5 py-8 text-sm text-muted-foreground">The preview appears when the report is built.</p></Card>
                    )}
                </div>

                <div className="order-1 grid gap-[18px] lg:order-2">
                    {report.summary && (
                        <Card>
                            <div className="px-[18px] pt-4 pb-1"><h3 className="text-sm font-semibold">Summary</h3></div>
                            <p className="px-[18px] text-sm leading-relaxed">{report.summary}</p>
                            <dl className="grid grid-cols-2 gap-3 px-[18px] py-4">
                                {report.tiles.map((t) => (
                                    <div key={t.label} className="rounded-lg bg-muted/60 px-3 py-2.5">
                                        <dt className="text-xs text-muted-foreground">{t.label}</dt>
                                        <dd className="mt-0.5 text-lg font-semibold tabular-nums">{t.value}<span className="text-xs font-normal text-muted-foreground">{t.unit}</span></dd>
                                    </div>
                                ))}
                            </dl>
                        </Card>
                    )}

                    <Card>
                        <form onSubmit={save} className="grid gap-4 px-[18px] py-4">
                            <div><h3 className="text-sm font-semibold">Your notes</h3><p className="mt-0.5 text-xs text-muted-foreground">Page 5 of the report, and the work note goes in the e-mail too.</p></div>
                            <Field id="work_notes" label="Work done this month" hint="Updates, fixes, backups, anything you did" error={notes.errors.work_notes}>
                                <Textarea id="work_notes" rows={5} disabled={sent} value={notes.data.work_notes} onChange={(e) => notes.setData('work_notes', e.target.value)} placeholder="Updated WordPress and plugins. Renewed hosting until September." />
                            </Field>
                            <Field id="next_notes" label="Next month" error={notes.errors.next_notes}>
                                <Textarea id="next_notes" rows={3} disabled={sent} value={notes.data.next_notes} onChange={(e) => notes.setData('next_notes', e.target.value)} placeholder="Compress the tour page photos." />
                            </Field>
                            {!sent && <div className="flex justify-end"><Button type="submit" size="sm" disabled={notes.processing || !notes.isDirty}>{notes.processing ? 'Saving…' : 'Save notes'}</Button></div>}
                        </form>
                    </Card>

                    <Card>
                        <div className="grid gap-2 px-[18px] py-4 text-sm">
                            <h3 className="font-semibold">Goes to</h3>
                            {sent ? (
                                <p>Sent {dateTime(report.sent_at)} to <strong>{report.sent_to.join(', ')}</strong>.</p>
                            ) : report.recipients.length ? (
                                <p className="[overflow-wrap:anywhere]">{report.recipients.join(', ')} <Link href={report.clients_link} className="text-xs text-primary hover:underline">Change</Link></p>
                            ) : (
                                <p className="text-flag-high">No report e-mail for {report.client} yet. <Link href={report.clients_link} className="underline">Add one on the Clients page</Link>.</p>
                            )}
                            {!report.mail_ready && <p className="text-xs text-flag-high">E-mail is not set up on this server, so reports cannot be sent from here yet.</p>}
                            {notes.isDirty && !sent && <p className="text-xs text-muted-foreground">Save your notes before sending.</p>}
                        </div>
                    </Card>

                    <div className="flex flex-wrap gap-2">
                        {urls.pdf && <Button asChild variant="outline" size="sm" className="sm:hidden"><a href={`${urls.pdf}?download=1`}><Download aria-hidden />PDF</a></Button>}
                        {!sent && (
                            <Button variant="outline" size="sm" disabled={rebuilding || report.status === 'building'} onClick={() => router.post(urls.rebuild, {}, { preserveScroll: true, onStart: () => setRebuilding(true), onFinish: () => { setRebuilding(false); frame.current?.contentWindow?.location.reload(); } })}>
                                <RefreshCw aria-hidden className={rebuilding ? 'animate-spin' : ''} />{rebuilding ? 'Updating…' : 'Update numbers'}
                            </Button>
                        )}
                        <Button variant="ghost" size="sm" className="text-flag-high" onClick={() => setDeleting(true)}><Trash2 aria-hidden />Delete</Button>
                    </div>
                    {report.built_at && !sent && <p className="text-xs text-muted-foreground">Numbers frozen {dateTime(report.built_at)}. Update them after fixing a renewal date or closing an incident.</p>}
                </div>
            </div>

            <ConfirmDialog
                open={sending}
                title={`Send the ${report.month_label} report?`}
                confirmLabel="Send"
                busy={busy}
                onCancel={() => setSending(false)}
                onConfirm={() => router.post(urls.send, {}, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); setSending(false); } })}
            >
                <p>The PDF goes to <strong className="[overflow-wrap:anywhere]">{report.recipients.join(', ')}</strong> with a short summary. Replies come to you. After sending, the report and its notes stay as they are.</p>
            </ConfirmDialog>
            <ConfirmDialog
                open={deleting}
                title="Delete this report?"
                confirmLabel="Delete"
                busy={busy}
                onCancel={() => setDeleting(false)}
                onConfirm={() => router.delete(urls.destroy, { onStart: () => setBusy(true), onFinish: () => { setBusy(false); setDeleting(false); } })}
            >
                <p>{sent ? 'The client keeps the copy they were sent. ' : ''}You can build it again later from Build a report.</p>
            </ConfirmDialog>
        </AdminLayout>
    );
}
