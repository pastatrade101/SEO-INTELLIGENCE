import { router } from '@inertiajs/react';
import { Download, FileText, Square, Trash2 } from 'lucide-react';
import { useState } from 'react';
import CheckStatus from '@/components/admin/CheckStatus';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Button } from '@/components/ui/button';
import { ago, dateTime, num } from '@/lib/format';

// "15 Dec, 12:00": short enough for a table cell; the full date is in the tooltip.
const shortFmt = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const short = (iso) => (iso ? shortFmt.format(new Date(iso)) : '–');

const linkClass = 'inline-flex items-center gap-1 text-primary underline-offset-4 hover:underline';

// Checks with their report links and the stop and delete actions. Deleting
// asks first, and says when the site's engine data goes with the check.
export default function CheckTable({ checks, compact = false }) {
    const [deleting, setDeleting] = useState(null);
    const [busy, setBusy] = useState(null);
    const act = (method, url, id) => router.visit(url, {
        method,
        preserveScroll: true,
        onStart: () => setBusy(id),
        onFinish: () => { setBusy(null); setDeleting(null); },
    });

    if (checks.length === 0) return <p className="px-4 py-6 text-sm text-muted-foreground">No checks here.</p>;

    return (
        <>
            <div className="overflow-x-auto">
                <table className="w-full min-w-[720px] text-sm">
                    <thead className="text-left text-xs text-muted-foreground">
                        <tr className="border-b border-hairline">
                            <th scope="col" className="px-4 py-2.5 font-medium">Site</th>
                            <th scope="col" className="px-3 py-2.5 font-medium">Status</th>
                            <th scope="col" className="px-3 py-2.5 text-right font-medium">Pages</th>
                            <th scope="col" className="px-3 py-2.5 font-medium">Started</th>
                            <th scope="col" className="px-3 py-2.5 font-medium">Kept until</th>
                            <th scope="col" className="px-3 py-2.5 font-medium">Report</th>
                            <th scope="col" className="px-4 py-2.5 text-right font-medium"><span className="sr-only">Actions</span></th>
                        </tr>
                    </thead>
                    <tbody>
                        {checks.map((c) => (
                            <tr key={c.id} className="border-b border-hairline last:border-0 align-top">
                                <td className="min-w-40 px-4 py-3">
                                    <div className="font-mono font-medium [overflow-wrap:anywhere]">{c.host}</div>
                                    {c.intent && <div className="mt-1 text-xs text-muted-foreground">{c.intent}</div>}
                                    {c.error && <div className="mt-1 max-w-xs text-xs text-flag-high">{c.error}</div>}
                                </td>
                                <td className="px-3 py-3"><CheckStatus status={c.status} verdict={c.verdict} />{c.serious_issues > 0 && <div className="mt-1 text-xs text-muted-foreground">{num(c.serious_issues)} serious</div>}</td>
                                <td className="px-3 py-3 text-right tabular-nums">{c.pages_checked != null ? num(c.pages_checked) : '–'}<div className="text-xs text-muted-foreground">of {num(c.max_pages)}</div></td>
                                <td className="px-3 py-3 whitespace-nowrap" title={dateTime(c.started_at)}>
                                    {ago(c.started_at)}
                                    {!compact && c.finished_at && <div className="text-xs text-muted-foreground" title={dateTime(c.finished_at)}>ended {short(c.finished_at)}</div>}
                                </td>
                                <td className="px-3 py-3 whitespace-nowrap" title={c.kept_until ? dateTime(c.kept_until) : undefined}>{c.kept_until ? short(c.kept_until) : c.status === 'running' ? 'After it ends' : 'Kept'}</td>
                                <td className="px-3 py-3">
                                    <div className="flex flex-wrap gap-x-3 gap-y-1">
                                        <a href={c.links.report} target="_blank" rel="noreferrer" className={linkClass}><FileText size={14} aria-hidden />{c.status === 'running' ? 'Progress' : 'Report'}</a>
                                        {c.links.pdf && <a href={c.links.pdf} className={linkClass}><Download size={14} aria-hidden />PDF</a>}
                                        {!compact && c.links.markdown && <a href={c.links.markdown} className={linkClass}><Download size={14} aria-hidden />Markdown</a>}
                                    </div>
                                </td>
                                <td className="px-4 py-3 text-right">
                                    {c.status === 'running'
                                        ? <Button variant="outline" size="sm" disabled={busy === c.id} onClick={() => act('post', c.links.stop, c.id)}><Square aria-hidden />Stop</Button>
                                        : <Button variant="ghost" size="sm" className="text-flag-high" onClick={() => setDeleting(c)} aria-label={`Delete the check of ${c.host}`}><Trash2 aria-hidden />Delete</Button>}
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            <ConfirmDialog
                open={deleting !== null}
                title={deleting ? `Delete the check of ${deleting.host}?` : ''}
                confirmLabel="Delete"
                busy={busy !== null}
                onCancel={() => setDeleting(null)}
                onConfirm={() => act('delete', deleting.links.delete, deleting.id)}
            >
                {deleting && (deleting.site_checks > 1
                    ? <p>The check and its report link go. The site's engine data stays, because {deleting.site_checks - 1 === 1 ? 'another check uses' : `${deleting.site_checks - 1} other checks use`} it.</p>
                    : <p>The check, its report and everything the engine stored for {deleting.host} are deleted now. This cannot be undone.</p>)}
            </ConfirmDialog>
        </>
    );
}
