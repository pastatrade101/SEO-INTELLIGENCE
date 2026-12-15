import { Link, router, useForm, usePage } from '@inertiajs/react';
import { ArrowLeft, ChevronRight, ExternalLink, FileSearch, MailCheck, Pencil, Trash2 } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field, PlanCards, Segmented } from '@/components/admin/FormBits';
import { FindFormsDialog, FormRow, RemoveFormDialog } from '@/components/admin/FormChecks';
import IncidentList from '@/components/admin/IncidentList';
import Modal from '@/components/admin/Modal';
import { every, MonitorState, SITE_STATUS } from '@/components/admin/MonitorBits';
import { day as dayLabel, EditRenewalDialog, RenewalActions, RenewedDialog, Source, Standing } from '@/components/admin/RenewalBits';
import { RemoveTestDialog, TestMessageDialog, TestRow } from '@/components/admin/TestMessages';
import { ReportStatus } from '@/pages/Admin/Reports/Index';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { ago, dateTime, num } from '@/lib/format';

const STATUS_BADGE = { trial: 'low', active: 'ok', paused: 'default', cancelled: 'outline' };
const day = (d) => new Date(`${d}T00:00:00`).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });

// One client site: its checks with their last result, its incidents, and
// its plan and status (edited in a popup; pausing switches every check off).
export default function SiteShow({ site, monitors, incidents, error, plans, statuses, renewals = [], reports = [], renewals_link, find_forms = false, test_defaults = {} }) {
    const { admin } = usePage().props;
    const [editing, setEditing] = useState(false);
    const [removing, setRemoving] = useState(false);
    const [busy, setBusy] = useState(false);
    const [editingRenewal, setEditingRenewal] = useState(null);
    const [renewing, setRenewing] = useState(null);
    const [finding, setFinding] = useState(find_forms);
    const [removingForm, setRemovingForm] = useState(null);
    const [settingTest, setSettingTest] = useState(false);
    const [removingTest, setRemovingTest] = useState(null);
    const checks = monitors.filter((m) => m.kind !== 'form' && m.kind !== 'submit');
    const forms = monitors.filter((m) => m.kind === 'form');
    const tests = monitors.filter((m) => m.kind === 'submit');
    const closeFinder = () => {
        setFinding(false);
        // Opened by the add-site step: drop ?find=forms so a reload does not open it again.
        if (find_forms) window.history.replaceState(window.history.state, '', window.location.pathname);
    };
    const form = useForm({ plan_id: site.plan_id ?? '', status: site.status, renews_on: site.renews_on ?? '', notes: site.notes ?? '' });

    const closeEdit = () => {
        if (form.processing) return;
        form.reset();
        form.clearErrors();
        setEditing(false);
    };
    const save = (e) => {
        e.preventDefault();
        form.transform((d) => ({ ...d, plan_id: d.plan_id === '' ? null : d.plan_id, renews_on: d.renews_on || null }));
        form.put(site.update, { preserveState: true, preserveScroll: true, onSuccess: () => { form.setDefaults(); setEditing(false); } });
    };

    return (
        <AdminLayout title={site.host} active="sites">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker"><Link href={admin.sites} className="inline-flex items-center gap-1"><ArrowLeft size={14} aria-hidden />Status board</Link></p>
                        <h1>{site.host.replace(/^www\./, '')}</h1>
                    </div>
                    <div>
                        <Button asChild variant="outline" className="hidden sm:inline-flex"><a href={site.url} target="_blank" rel="noreferrer"><ExternalLink aria-hidden />Open site</a></Button>
                        <Button onClick={() => setEditing(true)}><Pencil aria-hidden />Edit</Button>
                    </div>
                </div>
                <p className="mt-2">
                    {site.client.name}{site.plan ? ` · ${site.plan}` : ''} · {SITE_STATUS[site.status]}
                    {' · '}<a href={site.url} target="_blank" rel="noreferrer" className="text-primary underline-offset-4 hover:underline [overflow-wrap:anywhere]">{site.url}</a>
                </p>
            </header>
            {error && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">The engine did not answer: {error}</div>}

            <div className="grid gap-[18px]">
                <Card>
                    <div className="overview-priorities-heading"><div><h3>Checks</h3><p>What the monitor looks at, and the last result of each.</p></div></div>
                    <ul className="border-t border-hairline md:hidden">
                        {checks.map((m) => (
                            <li key={m.id} className="border-b border-hairline px-4 py-3 last:border-0">
                                <div className="flex items-center justify-between gap-3"><span className="font-medium">{m.name}</span><MonitorState state={m.state} /></div>
                                <div className="mt-1 text-xs text-muted-foreground">
                                    {m.last_checked_at ? `Checked ${ago(m.last_checked_at)}` : 'Not checked yet'}
                                    {m.latency_ms != null && ` · ${num(m.latency_ms)} ms`}
                                    {m.days_remaining != null && ` · expires in ${num(m.days_remaining)} days`}
                                    {' · '}{every(m.interval_seconds)}
                                </div>
                                {m.error && <div className="mt-1 text-xs text-flag-high">{m.error}</div>}
                            </li>
                        ))}
                    </ul>
                    <div className="hidden overflow-x-auto border-t border-hairline md:block">
                        <table className="w-full min-w-[680px] text-sm">
                            <thead className="text-left text-xs text-muted-foreground">
                                <tr className="border-b border-hairline">
                                    <th scope="col" className="px-4 py-2.5 font-medium">Check</th>
                                    <th scope="col" className="px-3 py-2.5 font-medium">State</th>
                                    <th scope="col" className="px-3 py-2.5 font-medium">Last result</th>
                                    <th scope="col" className="px-4 py-2.5 font-medium">How often</th>
                                </tr>
                            </thead>
                            <tbody>
                                {checks.map((m) => (
                                    <tr key={m.id} className="border-b border-hairline align-top last:border-0">
                                        <td className="px-4 py-3"><div className="font-medium">{m.name}</div><div className="text-xs text-muted-foreground [overflow-wrap:anywhere]">{m.target}</div></td>
                                        <td className="px-3 py-3"><MonitorState state={m.state} />{m.since && m.state !== 'unknown' && <div className="mt-1 text-xs text-muted-foreground" title={dateTime(m.since)}>since {ago(m.since)}</div>}</td>
                                        <td className="px-3 py-3">
                                            {m.last_checked_at ? <span title={dateTime(m.last_checked_at)}>{ago(m.last_checked_at)}</span> : <span className="text-muted-foreground">Not yet</span>}
                                            {m.latency_ms != null && <span className="text-muted-foreground"> · {num(m.latency_ms)} ms</span>}
                                            {m.days_remaining != null && <span className="text-muted-foreground"> · expires in {num(m.days_remaining)} days</span>}
                                            {m.error && <div className="mt-1 text-xs text-flag-high">{m.error}</div>}
                                        </td>
                                        <td className="px-4 py-3 whitespace-nowrap text-muted-foreground">{every(m.interval_seconds)}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                    </div>
                </Card>

                <Card>
                    <div className="overview-priorities-heading">
                        <div>
                            <h3>Forms</h3>
                            <p>Checked every morning at about 06:00; nothing is sent, and two failing mornings in a row raise an alert. A weekly test message, only with the client's OK, alerts the first time its reply e-mail does not arrive.</p>
                        </div>
                        <div className="flex flex-wrap gap-2">
                            <Button size="sm" variant="outline" onClick={() => setSettingTest(true)} disabled={site.status === 'cancelled'}><MailCheck aria-hidden />Weekly test</Button>
                            <Button size="sm" variant="outline" onClick={() => setFinding(true)} disabled={site.status === 'cancelled'}><FileSearch aria-hidden />Find forms</Button>
                        </div>
                    </div>
                    {forms.length === 0 && tests.length === 0 ? (
                        <p className="border-t border-hairline px-[18px] py-4 text-sm text-muted-foreground">No forms watched yet. Find forms reads the home and contact pages and lists the forms and booking widgets on them.</p>
                    ) : (
                        <ul className="border-t border-hairline">
                            {forms.map((m) => <FormRow key={m.id} m={m} onRemove={setRemovingForm} />)}
                            {tests.map((m) => <TestRow key={m.id} m={m} onRemove={setRemovingTest} />)}
                        </ul>
                    )}
                </Card>

                <Card>
                    <div className="overview-priorities-heading">
                        <div><h3>Renewals</h3><p>Domain and certificate dates update by themselves. You get an e-mail before each date.</p></div>
                        <Button asChild size="sm" variant="outline"><Link href={renewals_link}>All renewals</Link></Button>
                    </div>
                    {renewals.length === 0 ? (
                        <p className="border-t border-hairline px-[18px] py-4 text-sm text-muted-foreground">No dates yet. The domain and certificate dates appear within the hour.</p>
                    ) : (
                        <ul className="border-t border-hairline">
                            {renewals.map((r) => (
                                <li key={r.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-hairline px-[18px] py-3 last:border-0">
                                    <div className="min-w-0 flex-1">
                                        <div className="font-medium">{r.kind_label}{r.provider && <span className="font-normal text-muted-foreground"> · {r.provider}</span>}</div>
                                        <div className="text-xs text-muted-foreground">{dayLabel(r.expires_on)} · <Source row={r} /></div>
                                    </div>
                                    <Standing row={r} />
                                    <RenewalActions row={r} onRenewed={setRenewing} onEdit={setEditingRenewal} />
                                </li>
                            ))}
                        </ul>
                    )}
                </Card>

                {reports.length > 0 && (
                    <Card>
                        <div className="overview-priorities-heading"><div><h3>Monthly reports</h3><p>The latest reports for this site.</p></div></div>
                        <ul className="border-t border-hairline">
                            {reports.map((r) => (
                                <li key={r.id} className="border-b border-hairline last:border-0">
                                    <Link href={r.link} className="flex items-center gap-3 px-[18px] py-3 hover:bg-muted/40">
                                        <span className="min-w-0 flex-1"><span className="font-medium">{r.month_label}</span>{r.uptime && <span className="block text-xs text-muted-foreground">Uptime {r.uptime}{r.score != null && ` · SEO ${r.score}/100`}</span>}</span>
                                        <ReportStatus status={r.status} />
                                        <ChevronRight size={16} aria-hidden className="text-muted-foreground" />
                                    </Link>
                                </li>
                            ))}
                        </ul>
                    </Card>
                )}

                <Card>
                    <div className="overview-priorities-heading"><div><h3>Incidents</h3><p>Problems found on this site, newest first.</p></div></div>
                    <IncidentList incidents={incidents} showSite={false} empty="No incidents for this site." />
                </Card>

                <Card>
                    <div className="overview-priorities-heading">
                        <div><h3>Plan and status</h3><p>Paused and cancelled sites are not checked.</p></div>
                        <Button size="sm" variant="outline" onClick={() => setEditing(true)}><Pencil aria-hidden />Edit</Button>
                    </div>
                    <dl className="grid grid-cols-2 gap-4 border-t border-hairline px-[18px] py-4 text-sm sm:grid-cols-4">
                        <div><dt className="text-xs text-muted-foreground">Plan</dt><dd className="mt-1 font-medium">{site.plan ?? 'No plan'}</dd></div>
                        <div><dt className="text-xs text-muted-foreground">Status</dt><dd className="mt-1"><Badge variant={STATUS_BADGE[site.status]}>{SITE_STATUS[site.status]}</Badge></dd></div>
                        <div><dt className="text-xs text-muted-foreground">Renews on</dt><dd className="mt-1 font-medium">{site.renews_on ? day(site.renews_on) : <span className="font-normal text-muted-foreground">Not set</span>}</dd></div>
                        <div><dt className="text-xs text-muted-foreground">Watched since</dt><dd className="mt-1 font-medium">{site.started_on ? day(site.started_on) : '–'}</dd></div>
                    </dl>
                    {site.notes && <p className="border-t border-hairline px-[18px] py-4 text-sm whitespace-pre-line text-muted-foreground">{site.notes}</p>}
                </Card>
            </div>

            <Modal
                open={editing}
                onClose={closeEdit}
                onSubmit={save}
                icon={Pencil}
                title="Plan and status"
                description={`${site.client.name} · ${site.host.replace(/^www\./, '')}`}
                footer={
                    <>
                        <Button type="button" variant="ghost" className="mr-auto text-flag-high" onClick={() => { closeEdit(); setRemoving(true); }}><Trash2 aria-hidden />Stop watching</Button>
                        <Button type="button" variant="outline" onClick={closeEdit} disabled={form.processing}>Cancel</Button>
                        <Button type="submit" disabled={form.processing || !form.isDirty}>{form.processing ? 'Saving…' : 'Save'}</Button>
                    </>
                }
            >
                <PlanCards plans={plans} value={form.data.plan_id} onChange={(v) => form.setData('plan_id', v)} error={form.errors.plan_id} />
                <div className="grid gap-4 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-start">
                    <Segmented name="status" label="Status" value={form.data.status} onChange={(v) => form.setData('status', v)} options={statuses.map((s) => [s, SITE_STATUS[s]])} />
                    <Field id="renews_on" label="Plan renews on" error={form.errors.renews_on}>
                        <Input id="renews_on" type="date" className="h-10" value={form.data.renews_on} onChange={(e) => form.setData('renews_on', e.target.value)} />
                    </Field>
                </div>
                <Field id="notes" label="Notes" hint="Hosting company, who to call, anything to remember" error={form.errors.notes}>
                    <Textarea id="notes" rows={3} value={form.data.notes} onChange={(e) => form.setData('notes', e.target.value)} />
                </Field>
            </Modal>

            <FindFormsDialog open={finding} onClose={closeFinder} scanUrl={site.forms_scan} storeUrl={site.forms_store} site={site.host.replace(/^www\./, '')} />
            <RemoveFormDialog form={removingForm} onClose={() => setRemovingForm(null)} />
            <TestMessageDialog open={settingTest} onClose={() => setSettingTest(false)} storeUrl={site.tests_store} defaults={test_defaults} site={site.host.replace(/^www\./, '')} />
            <RemoveTestDialog test={removingTest} onClose={() => setRemovingTest(null)} />
            {editingRenewal && <EditRenewalDialog row={editingRenewal} onClose={() => setEditingRenewal(null)} />}
            {renewing && <RenewedDialog row={renewing} onClose={() => setRenewing(null)} />}

            <ConfirmDialog
                open={removing}
                title={`Stop watching ${site.host.replace(/^www\./, '')}?`}
                confirmLabel="Stop watching"
                busy={busy}
                onCancel={() => setRemoving(false)}
                onConfirm={() => router.delete(site.destroy, { onStart: () => setBusy(true), onFinish: () => { setBusy(false); setRemoving(false); } })}
            >
                <p>Its checks stop and their history and incidents are deleted. The client record stays. To stop checks for a while instead, set the status to Paused.</p>
            </ConfirmDialog>
        </AdminLayout>
    );
}
