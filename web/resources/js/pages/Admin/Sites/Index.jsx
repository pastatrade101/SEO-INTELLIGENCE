import { Link } from '@inertiajs/react';
import { ChevronRight, Plus } from 'lucide-react';
import { useState } from 'react';
import AddSiteDialog from '@/components/admin/AddSiteDialog';
import AdminLayout from '@/components/admin/AdminLayout';
import { KIND_LABEL, Light, SITE_STATUS } from '@/components/admin/MonitorBits';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { ago, dateTime, num } from '@/lib/format';

// The status board: every client site with a light, its home page, uptime
// over the last day, certificate days left and open incidents. A table on
// wide screens, a list of cards on phones.
const bare = (host) => host.replace(/^www\./, '');

function HomeLine({ site, compact = false }) {
    const h = site.home;
    if (site.status === 'paused' || site.status === 'cancelled') return <span className="text-muted-foreground">{SITE_STATUS[site.status]}{compact ? '' : ': not checked'}</span>;
    if (!h || h.state === 'unknown') return <span className="text-muted-foreground">{compact ? 'Waiting' : 'Waiting for the first check'}</span>;
    if (h.state === 'down') return <span className="text-flag-high">Down{!compact && h.since ? ` since ${ago(h.since)}` : ''}{!compact && h.error ? ` · ${h.error}` : ''}</span>;
    return (
        <span>
            {h.state === 'degraded' ? 'Slow' : 'Up'}
            {h.latency_ms != null && <span className="text-muted-foreground"> · {num(h.latency_ms)} ms</span>}
            {!compact && h.since && <span className="text-muted-foreground"> · since {ago(h.since)}</span>}
        </span>
    );
}

function Uptime({ uptime }) {
    if (!uptime) return <span className="text-muted-foreground">–</span>;
    const p = uptime.percent;
    return (
        <span title={`${num(uptime.checks)} checks since ${dateTime(uptime.since)}`} className={p < 99 ? 'text-flag-high' : p < 99.9 ? 'text-sev-medium' : ''}>
            {p.toFixed(p === 100 ? 0 : 2)}%
        </span>
    );
}

function SslDays({ days }) {
    if (days == null) return <span className="text-muted-foreground">–</span>;
    return <span className={days <= 7 ? 'text-flag-high' : days <= 14 ? 'text-sev-medium' : ''}>{num(days)} days</span>;
}

function Forms({ forms, compact = false }) {
    if (!forms) return <span className="text-muted-foreground">None</span>;
    if (forms.state === 'waiting') return <span className="text-muted-foreground">{compact ? 'Waiting' : 'First check tomorrow'}</span>;
    const when = forms.last_checked_at ? <span className="text-muted-foreground" title={dateTime(forms.last_checked_at)}> · {ago(forms.last_checked_at)}</span> : null;
    if (forms.state === 'failing') {
        return <span className="text-flag-high">{forms.count > 1 ? `${forms.failing} of ${forms.count} failing` : 'Failing'}{!compact && when}</span>;
    }
    return <span>{forms.count > 1 ? `${forms.count} passed` : 'Passed'}{!compact && when}</span>;
}

const others = (s) => s.monitors.filter((m) => !['http', 'ssl', 'form', 'submit'].includes(m.kind));
const otherVariant = (state) => (state === 'up' ? 'outline' : state === 'down' ? 'high' : state === 'degraded' ? 'medium' : 'default');
const otherLabel = (m) => `${KIND_LABEL[m.kind] ?? m.name}${m.state === 'down' ? ' failing' : m.state === 'degraded' ? ' warning' : ''}`;

export default function SitesIndex({ sites, counts, error, offline, alerts_to, clients, plans, intervals, store }) {
    const [adding, setAdding] = useState(false);
    const add = (
        <Button onClick={() => setAdding(true)}>
            <Plus aria-hidden />
            Add a site
        </Button>
    );

    return (
        <AdminLayout title="Status board" active="sites">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Client sites</p>
                        <h1>Status board</h1>
                    </div>
                    <div>{add}</div>
                </div>
                <p className="mt-2">
                    {num(counts.all)} {counts.all === 1 ? 'site' : 'sites'} watched from this server.
                    {' '}{alerts_to?.length ? <>Alerts go to <strong className="text-foreground">{alerts_to.join(', ')}</strong>.</> : alerts_to && <span className="text-flag-high">Alerts are off: the engine cannot send e-mail yet.</span>}
                </p>
                <div className="mt-3 flex flex-wrap gap-1.5 sm:gap-2">
                    {[['red', 'Down'], ['amber', 'Needs a look'], ['green', 'Fine'], ['grey', 'Not checked']].map(([k, label]) => (
                        <span key={k} className="inline-flex items-center gap-1.5 rounded-full border border-border bg-card px-2.5 py-1 text-xs sm:text-sm">
                            <Light light={k} className="size-2.5" />
                            {label} <strong className="tabular-nums">{num(counts[k])}</strong>
                        </span>
                    ))}
                </div>
            </header>

            {offline && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high"><strong>{offline.title}</strong> since {ago(offline.opened_at)}. Site alerts wait until this server is back online; the lights below may be out of date.</div>}
            {error && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">The engine did not answer: {error}</div>}

            <Card>
                {sites.length === 0 ? (
                    <div className="flex flex-col items-start gap-3 px-5 py-8 text-sm text-muted-foreground">
                        No client sites yet.
                        {add}
                    </div>
                ) : (
                    <>
                        <ul className="md:hidden">
                            {sites.map((s) => (
                                <li key={s.id} className="border-b border-hairline last:border-0">
                                    <Link href={s.link} className="flex items-start gap-3 px-4 py-3.5">
                                        <Light light={s.light} className="mt-1.5" />
                                        <span className="min-w-0 flex-1">
                                            <span className="flex items-center gap-2">
                                                <span className="truncate font-medium" title={s.url}>{bare(s.host)}</span>
                                                {s.incidents > 0 && <Badge variant="high" className="shrink-0">{num(s.incidents)} open</Badge>}
                                            </span>
                                            <span className="block truncate text-xs text-muted-foreground">{s.client}{s.plan ? ` · ${s.plan}` : ''}{s.status !== 'active' ? ` · ${SITE_STATUS[s.status]}` : ''}</span>
                                            <span className="mt-2.5 grid grid-cols-2 gap-x-2 gap-y-2.5 text-xs min-[400px]:grid-cols-4">
                                                <span><span className="block text-muted-foreground">Home page</span><HomeLine site={s} compact /></span>
                                                <span><span className="block text-muted-foreground">Uptime, 24 h</span><Uptime uptime={s.uptime} /></span>
                                                <span><span className="block text-muted-foreground">Certificate</span><SslDays days={s.ssl_days} /></span>
                                                <span><span className="block text-muted-foreground">Forms</span><Forms forms={s.forms} compact /></span>
                                            </span>
                                            {others(s).some((m) => m.state === 'down' || m.state === 'degraded') && (
                                                <span className="mt-2 flex flex-wrap gap-1">
                                                    {others(s).filter((m) => m.state === 'down' || m.state === 'degraded').map((m) => <Badge key={m.kind} variant={otherVariant(m.state)}>{otherLabel(m)}</Badge>)}
                                                </span>
                                            )}
                                        </span>
                                        <ChevronRight size={18} aria-hidden className="mt-1 shrink-0 text-muted-foreground" />
                                    </Link>
                                </li>
                            ))}
                        </ul>
                        <div className="hidden overflow-x-auto md:block">
                            <table className="w-full min-w-[860px] text-sm">
                                <thead className="text-left text-xs text-muted-foreground">
                                    <tr className="border-b border-hairline">
                                        <th scope="col" className="px-4 py-2.5 font-medium">Site</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Home page</th>
                                        <th scope="col" className="px-3 py-2.5 text-right font-medium">Uptime, 24 h</th>
                                        <th scope="col" className="px-3 py-2.5 text-right font-medium">Certificate</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Forms</th>
                                        <th scope="col" className="px-3 py-2.5 font-medium">Other checks</th>
                                        <th scope="col" className="px-4 py-2.5 text-right font-medium">Incidents</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {sites.map((s) => (
                                        <tr key={s.id} className="border-b border-hairline align-top last:border-0 hover:bg-muted/30">
                                            <td className="px-4 py-3">
                                                <Link href={s.link} className="flex items-start gap-2.5">
                                                    <Light light={s.light} className="mt-1" />
                                                    <span className="min-w-0">
                                                        <span className="block font-medium [overflow-wrap:anywhere]" title={s.url}>{bare(s.host)}</span>
                                                        <span className="block text-xs text-muted-foreground">{s.client}{s.plan ? ` · ${s.plan}` : ''}{s.status !== 'active' ? ` · ${SITE_STATUS[s.status]}` : ''}</span>
                                                    </span>
                                                </Link>
                                            </td>
                                            <td className="px-3 py-3"><HomeLine site={s} /></td>
                                            <td className="px-3 py-3 text-right tabular-nums"><Uptime uptime={s.uptime} /></td>
                                            <td className="px-3 py-3 text-right tabular-nums"><SslDays days={s.ssl_days} /></td>
                                            <td className="px-3 py-3 whitespace-nowrap"><Forms forms={s.forms} /></td>
                                            <td className="px-3 py-3">
                                                <div className="flex flex-wrap gap-1">
                                                    {others(s).map((m) => <Badge key={m.kind} variant={otherVariant(m.state)}>{otherLabel(m)}</Badge>)}
                                                </div>
                                            </td>
                                            <td className="px-4 py-3 text-right tabular-nums">{s.incidents > 0 ? <Badge variant="high">{num(s.incidents)} open</Badge> : <span className="text-muted-foreground">None</span>}</td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    </>
                )}
            </Card>
            <p className="mt-3 text-xs text-muted-foreground">Response times are measured from one server, not from visitors' phones. The board refreshes its data every minute.</p>

            <AddSiteDialog open={adding} onClose={() => setAdding(false)} clients={clients} plans={plans} intervals={intervals} store={store} />
        </AdminLayout>
    );
}
