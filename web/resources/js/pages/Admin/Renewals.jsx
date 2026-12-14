import { Link, router } from '@inertiajs/react';
import { CalendarPlus, RefreshCw } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import { AddRenewalDialog, day, EditRenewalDialog, RenewalActions, RenewedDialog, Source, Standing } from '@/components/admin/RenewalBits';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { num } from '@/lib/format';

const NEED = { domain: 'domain date', hosting: 'hosting date' };

// Renewals: every date that keeps a client site online, soonest first.
// Domain and certificate dates are looked up by the app; hosting and the
// care plan are typed in. Reminders go to the admin by e-mail.
export default function Renewals({ renewals, show, counts, missing, sites, kinds, store, refresh }) {
    const [adding, setAdding] = useState(null);
    const [editing, setEditing] = useState(null);
    const [renewing, setRenewing] = useState(null);
    const [checking, setChecking] = useState(false);
    const filter = (value) => router.get(window.location.pathname, value === 'all' ? { show: 'all' } : {}, { preserveScroll: true, preserveState: true, replace: true });

    return (
        <AdminLayout title="Renewals" active="renewals">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Client sites</p>
                        <h1>Renewals</h1>
                    </div>
                    <div>
                        <Button variant="outline" className="hidden sm:inline-flex" disabled={checking} onClick={() => router.post(refresh, {}, { preserveScroll: true, onStart: () => setChecking(true), onFinish: () => setChecking(false) })}>
                            <RefreshCw aria-hidden className={checking ? 'animate-spin' : ''} />{checking ? 'Checking…' : 'Check dates now'}
                        </Button>
                        <Button onClick={() => setAdding({})}><CalendarPlus aria-hidden />Add a date</Button>
                    </div>
                </div>
                <p className="mt-2">
                    Domain and certificate dates update by themselves; hosting and plan dates are typed in. You get an e-mail before each date.
                    {counts.soon > 0 && <> <strong className="text-foreground">{num(counts.soon)} due within 30 days.</strong></>}
                </p>
                <div className="mt-3 flex flex-wrap gap-1.5 sm:gap-2" role="group" aria-label="Show">
                    {[['soon', 'Next 90 days'], ['all', `All dates · ${num(counts.total)}`]].map(([v, label]) => (
                        <button key={v} type="button" onClick={() => filter(v)} aria-pressed={show === v} className={`rounded-full border px-3 py-1 text-xs sm:text-sm ${show === v ? 'border-foreground bg-foreground text-background' : 'border-border bg-card text-muted-foreground hover:text-foreground'}`}>
                            {label}
                        </button>
                    ))}
                </div>
            </header>

            <div className="grid gap-[18px]">
                {missing.length > 0 && (
                    <Card>
                        <div className="overview-priorities-heading"><div><h3>Dates still missing</h3><p>Add them so no renewal slips past. Hosting dates are on the hosting company's invoice.</p></div></div>
                        <ul className="border-t border-hairline">
                            {missing.map((m) => (
                                <li key={m.id} className="flex flex-col items-start gap-2 border-b border-hairline px-[18px] py-3 last:border-0 sm:flex-row sm:items-center sm:gap-3">
                                    <span className="min-w-0 sm:flex-1"><span className="font-medium">{m.host}</span><span className="block text-xs text-muted-foreground">{m.client}</span></span>
                                    {m.need.map((k) => (
                                        <Button key={k} size="sm" variant="outline" onClick={() => setAdding({ site: m.id, kind: k })}><CalendarPlus aria-hidden />Add {NEED[k]}</Button>
                                    ))}
                                </li>
                            ))}
                        </ul>
                    </Card>
                )}

                <Card>
                    {renewals.length === 0 ? (
                        <p className="px-5 py-8 text-sm text-muted-foreground">
                            {show === 'soon' && counts.later > 0 ? `Nothing expires in the next 90 days. ${num(counts.later)} later ${counts.later === 1 ? 'date is' : 'dates are'} under All dates.` : 'No renewal dates yet. Domain and certificate dates appear within the hour after a site is added.'}
                        </p>
                    ) : (
                        <>
                            <ul className="md:hidden">
                                {renewals.map((r) => (
                                    <li key={r.id} className="border-b border-hairline px-4 py-3.5 last:border-0">
                                        <div className="flex items-start justify-between gap-3">
                                            <div className="min-w-0">
                                                <div className="font-medium">{r.kind_label} <span className="font-normal text-muted-foreground">· {r.site.host}</span></div>
                                                <div className="text-xs text-muted-foreground">{day(r.expires_on)}{r.provider ? ` · ${r.provider}` : ''}</div>
                                            </div>
                                            <Standing row={r} />
                                        </div>
                                        {r.flags.length > 0 && <div className="mt-1.5 text-xs font-medium text-flag-high">Registry status: {r.flags.join(', ')}</div>}
                                        <div className="mt-2 flex items-center justify-between gap-3 text-xs text-muted-foreground">
                                            <Source row={r} />
                                            <RenewalActions row={r} onRenewed={setRenewing} onEdit={setEditing} />
                                        </div>
                                    </li>
                                ))}
                            </ul>
                            <div className="hidden overflow-x-auto md:block">
                                <table className="w-full min-w-[760px] text-sm">
                                    <thead className="text-left text-xs text-muted-foreground">
                                        <tr className="border-b border-hairline">
                                            <th scope="col" className="px-4 py-2.5 font-medium">Site</th>
                                            <th scope="col" className="px-3 py-2.5 font-medium">What</th>
                                            <th scope="col" className="px-3 py-2.5 font-medium">Expires</th>
                                            <th scope="col" className="px-3 py-2.5 font-medium">When</th>
                                            <th scope="col" className="px-3 py-2.5 font-medium">Date from</th>
                                            <th scope="col" className="px-4 py-2.5"><span className="sr-only">Actions</span></th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {renewals.map((r) => (
                                            <tr key={r.id} className="border-b border-hairline align-top last:border-0">
                                                <td className="px-4 py-3"><Link href={r.site.link} className="font-medium hover:underline">{r.site.host}</Link><div className="text-xs text-muted-foreground">{r.site.client}</div></td>
                                                <td className="px-3 py-3">
                                                    <div>{r.kind_label}</div>
                                                    <div className="text-xs text-muted-foreground">{[r.kind === 'plan' ? r.label : null, r.provider].filter(Boolean).join(' · ') || (r.kind !== 'ssl' && r.kind !== 'domain' ? r.label : '')}</div>
                                                    {r.flags.length > 0 && <Badge variant="high" className="mt-1">Registry: {r.flags.join(', ')}</Badge>}
                                                </td>
                                                <td className="px-3 py-3 whitespace-nowrap">{day(r.expires_on)}</td>
                                                <td className="px-3 py-3"><Standing row={r} /></td>
                                                <td className="px-3 py-3 text-xs text-muted-foreground"><Source row={r} /></td>
                                                <td className="px-4 py-2.5"><RenewalActions row={r} onRenewed={setRenewing} onEdit={setEditing} /></td>
                                            </tr>
                                        ))}
                                    </tbody>
                                </table>
                            </div>
                        </>
                    )}
                </Card>
            </div>

            {adding && <AddRenewalDialog open onClose={() => setAdding(null)} sites={sites} kinds={kinds} store={store} preset={adding} />}
            {editing && <EditRenewalDialog row={editing} onClose={() => setEditing(null)} />}
            {renewing && <RenewedDialog row={renewing} onClose={() => setRenewing(null)} />}
        </AdminLayout>
    );
}
