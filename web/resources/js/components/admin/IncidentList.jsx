import { Link, router } from '@inertiajs/react';
import { useState } from 'react';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { IncidentStatus, Severity } from '@/components/admin/MonitorBits';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { ago, dateTime, num } from '@/lib/format';

// Incidents with acknowledge (stops reminders) and resolve (asks for a short note).
export default function IncidentList({ incidents, showSite = true, empty = 'No incidents.' }) {
    const [resolving, setResolving] = useState(null);
    const [note, setNote] = useState('');
    const [busy, setBusy] = useState(null);
    const post = (url, data, id) => router.post(url, data, { preserveScroll: true, onStart: () => setBusy(id), onFinish: () => { setBusy(null); setResolving(null); setNote(''); } });

    if (incidents.length === 0) return <p className="overview-empty border-t border-hairline pt-4">{empty}</p>;

    return (
        <>
            <ul className="border-t border-hairline">
                {incidents.map((i) => (
                    <li key={i.id} className="grid gap-2 border-b border-hairline px-4 py-3 last:border-0 md:grid-cols-[minmax(0,1fr)_auto] md:items-center">
                        <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-2"><Severity severity={i.severity} /><IncidentStatus status={i.status} /><span className="font-medium">{i.title}</span></div>
                            <div className="mt-1 text-xs text-muted-foreground">
                                {showSite && i.site && <><Link href={i.site.link} className="font-mono text-primary">{i.site.host}</Link> · </>}
                                <span title={dateTime(i.opened_at)}>opened {ago(i.opened_at)}</span>
                                {i.events > 1 && ` · ${num(i.events)} events`}
                                {i.resolved_at && <span title={dateTime(i.resolved_at)}> · resolved {ago(i.resolved_at)}</span>}
                                {i.resolution && ` · ${i.resolution}`}
                            </div>
                        </div>
                        <div className="flex gap-2 md:justify-end">
                            {i.acknowledge && <Button size="sm" variant="outline" disabled={busy === i.id} onClick={() => post(i.acknowledge, {}, i.id)}>Acknowledge</Button>}
                            {i.resolve && <Button size="sm" variant="ghost" disabled={busy === i.id} onClick={() => setResolving(i)}>Resolve</Button>}
                        </div>
                    </li>
                ))}
            </ul>
            <ConfirmDialog
                open={resolving !== null}
                title={resolving ? `Resolve: ${resolving.title}` : ''}
                confirmLabel="Resolve"
                busy={busy !== null}
                onCancel={() => { setResolving(null); setNote(''); }}
                onConfirm={() => note.trim() && post(resolving.resolve, { note }, resolving.id)}
            >
                <label htmlFor="resolve-note" className="text-sm font-medium">What was done</label>
                <Textarea id="resolve-note" className="mt-1.5" rows={3} value={note} onChange={(e) => setNote(e.target.value)} placeholder="Host restarted the server" maxLength={500} />
                <p className="mt-1 text-xs text-muted-foreground">If the check still fails, a new incident opens.</p>
            </ConfirmDialog>
        </>
    );
}
