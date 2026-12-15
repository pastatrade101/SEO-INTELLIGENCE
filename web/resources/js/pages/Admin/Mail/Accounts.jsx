import { Link, router, useForm } from '@inertiajs/react';
import { CheckCircle2, CircleAlert, Inbox, KeyRound, LoaderCircle, Pause, Play, Plug, RefreshCw, Server, Star, Trash2, Wrench, Zap } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field } from '@/components/admin/FormBits';
import { AccountStatus } from '@/components/admin/MailBits';
import Modal from '@/components/admin/Modal';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { ago, dateTime, num } from '@/lib/format';

const keep = { preserveState: true, preserveScroll: true };
const SECURITY = { ssl: 'SSL/TLS', starttls: 'STARTTLS' };

// Admin → Mail → Mailboxes: connect the business mailboxes. Passwords are
// typed here, sealed on the server and never shown again.
export default function Accounts({ accounts, setup, routes }) {
    const [editing, setEditing] = useState(null);
    const [removing, setRemoving] = useState(null);
    const [removeBusy, setRemoveBusy] = useState(false);

    return (
        <AdminLayout title="Mailboxes" active="mailboxes">
            <div className="report-heading">
                <div>
                    <p className="report-kicker">Mail</p>
                    <h1>Mailboxes</h1>
                    <p>The business mailboxes the portal and the Makutano Sites phone app read. Removing one here deletes only the portal's copy.</p>
                </div>
                <div className="flex flex-wrap gap-2">
                    <Button variant="outline" asChild><Link href={routes.inbox}><Inbox aria-hidden />Inbox</Link></Button>
                    <Button onClick={() => setEditing('new')} disabled={!setup.configured}><Plug aria-hidden />Connect a mailbox</Button>
                </div>
            </div>

            {!setup.configured && (
                <div role="alert" className="report-notice bg-flag-high-bg text-flag-high">
                    <strong>Mailboxes cannot be connected yet.</strong> {setup.problem} Generate it on the server with <code>openssl rand -base64 32</code>, put it in the web app's .env as MAILBOX_SECRET_KEY, and restart the web app.
                </div>
            )}
            {!setup.sync_on && <div className="report-notice">Reading mailboxes is turned off on this server (MAILBOX_SYNC=off).</div>}

            {accounts.length === 0 ? (
                <Card className="px-6 py-10 text-center">
                    <Server size={28} className="mx-auto text-muted-foreground" aria-hidden />
                    <h2 className="mt-3 text-lg font-semibold">No mailbox yet</h2>
                    <p className="mx-auto mt-1 max-w-md text-sm text-muted-foreground">Connect {setup.contact || 'info@pastatrade101.com'}: quote requests from the portfolio and SEO Check arrive there.</p>
                    {setup.configured && <Button className="mt-5" onClick={() => setEditing('new')}><Plug aria-hidden />Connect a mailbox</Button>}
                </Card>
            ) : (
                <ul className="grid gap-4">
                    {accounts.map((a) => (
                        <li key={a.id}>
                            <Card className="p-5">
                                <div className="flex flex-wrap items-start gap-3">
                                    <div className="min-w-0 flex-1">
                                        <div className="flex flex-wrap items-center gap-2">
                                            <h2 className="text-base font-semibold [overflow-wrap:anywhere]">{a.email_address}</h2>
                                            <AccountStatus status={a.status} />
                                            {a.is_default && <span className="rounded-sm bg-accent px-1.5 py-0.5 text-[11px] font-semibold tracking-wide text-accent-foreground uppercase">Main</span>}
                                            <InstantBadge account={a} setup={setup} />
                                        </div>
                                        <p className="mt-0.5 text-sm text-muted-foreground">{a.display_name}</p>
                                    </div>
                                    <div className="flex flex-wrap gap-2">
                                        <Button size="sm" variant="outline" onClick={() => setEditing(a)}><Wrench aria-hidden />Fix settings</Button>
                                        {a.status !== 'paused' && <Button size="sm" variant="outline" onClick={() => router.post(`${routes.store}/${a.id}/sync`, {}, keep)}><RefreshCw className={a.syncing ? 'animate-spin' : ''} aria-hidden />Check now</Button>}
                                        <Button size="sm" variant="outline" onClick={() => router.post(`${routes.store}/${a.id}/pause`, { paused: a.status !== 'paused' }, keep)}>
                                            {a.status === 'paused' ? <><Play aria-hidden />Resume</> : <><Pause aria-hidden />Pause</>}
                                        </Button>
                                        {!a.is_default && accounts.length > 1 && <Button size="sm" variant="outline" onClick={() => router.post(`${routes.store}/${a.id}/default`, {}, keep)}><Star aria-hidden />Make main</Button>}
                                        <Button size="sm" variant="ghost" className="text-flag-high" onClick={() => setRemoving(a)}><Trash2 aria-hidden />Remove</Button>
                                    </div>
                                </div>
                                {a.status === 'error' && a.last_error && (
                                    <div className="mt-3 flex gap-2 rounded-lg bg-flag-high-bg px-3 py-2 text-sm text-flag-high">
                                        <CircleAlert size={16} className="mt-0.5 shrink-0" aria-hidden />
                                        <span>{a.last_error}<span className="ml-1 text-xs opacity-80">({dateTime(a.last_error_at)})</span></span>
                                    </div>
                                )}
                                <dl className="mt-4 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2 lg:grid-cols-4">
                                    <div><dt className="text-xs text-muted-foreground">Incoming</dt><dd className="font-mono text-[13px] [overflow-wrap:anywhere]">{a.imap_host}:{a.imap_port} · {SECURITY[a.imap_security]}</dd></div>
                                    <div><dt className="text-xs text-muted-foreground">Outgoing</dt><dd className="font-mono text-[13px] [overflow-wrap:anywhere]">{a.smtp_host ? `${a.smtp_host}:${a.smtp_port} · ${SECURITY[a.smtp_security]}` : <span className="font-sans text-muted-foreground">Not set: read only</span>}</dd></div>
                                    <div><dt className="text-xs text-muted-foreground">Brings in</dt><dd>{(setup.windows.find((w) => w.value === a.sync_days)?.label ?? 'Last 90 days')}{a.status === 'connected' && ` · ${num(a.messages)} messages`}</dd></div>
                                    <div><dt className="text-xs text-muted-foreground">Last checked</dt><dd>{a.last_synced_at ? ago(a.last_synced_at) : 'Not yet'}</dd></div>
                                    <div><dt className="text-xs text-muted-foreground">Username</dt><dd className="[overflow-wrap:anywhere]">{a.username}</dd></div>
                                </dl>
                            </Card>
                        </li>
                    ))}
                </ul>
            )}

            <p className="mt-6 text-xs text-muted-foreground">
                {setup.push
                    ? `New mail in an inbox is pushed to the Makutano Sites phone app (sender and subject only)${setup.idle_on ? ', within seconds of landing' : ''}.`
                    : 'Phone alerts for new mail need this site\'s Makutano Connect key (MAKUTANO_CONNECT_KEY). Until then the phone app still reads mail, without alerts.'}
            </p>

            <AccountDialog key={editing === 'new' ? 'new' : editing?.id ?? 'none'} account={editing} onClose={() => setEditing(null)} setup={setup} routes={routes} />
            <ConfirmDialog
                open={removing !== null}
                title={`Remove ${removing?.email_address ?? ''}?`}
                confirmLabel="Remove from the portal"
                busy={removeBusy}
                onCancel={() => setRemoving(null)}
                onConfirm={() => router.delete(`${routes.store}/${removing.id}`, { ...keep, onStart: () => setRemoveBusy(true), onFinish: () => { setRemoveBusy(false); setRemoving(null); } })}
            >
                The portal forgets this mailbox and its copy of the mail, and the phone app stops showing it. The mail itself stays on the mail server; nothing is deleted there.
            </ConfirmDialog>
        </AdminLayout>
    );
}

// Whether new mail reaches the portal (and the phone alert goes out) the moment it lands.
function InstantBadge({ account: a, setup }) {
    if (a.status !== 'connected' || !setup.idle_on) return null;
    if (a.instant === 'watching') {
        return (
            <span className="inline-flex items-center gap-1 rounded-sm bg-flag-ok-bg px-1.5 py-0.5 text-[11px] font-semibold text-flag-ok" title="The inbox line is open: new mail is read the moment it lands.">
                <Zap size={11} aria-hidden />Instant
            </span>
        );
    }
    const text = a.instant === 'unsupported'
        ? `Every ${setup.every_minutes} min (no instant on this server)`
        : a.instant === 'reconnecting' || a.instant === 'starting'
            ? 'Instant line reconnecting'
            : `Every ${setup.every_minutes} min`;

    return <span className="rounded-sm bg-muted px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground" title={a.instant_note ?? 'The instant line is not open; new mail is read on the regular schedule.'}>{text}</span>;
}

function AccountDialog({ account, onClose, setup, routes }) {
    const isNew = account === 'new';
    const a = isNew ? null : account;
    const preset = setup.presets[0];
    const form = useForm({
        display_name: a?.display_name ?? 'Pastatrade101',
        email_address: a?.email_address ?? (setup.contact || ''),
        username: a?.username ?? (setup.contact || ''),
        password: '',
        imap_host: a?.imap_host ?? preset?.imap.host ?? '',
        imap_port: a?.imap_port ?? preset?.imap.port ?? 993,
        imap_security: a?.imap_security ?? preset?.imap.security ?? 'ssl',
        smtp_host: a?.smtp_host ?? (a && a.imap_host !== preset?.imap.host ? '' : preset?.smtp?.host ?? ''),
        smtp_port: a?.smtp_port ?? preset?.smtp?.port ?? 465,
        smtp_security: a?.smtp_security ?? preset?.smtp?.security ?? 'ssl',
        sync_days: a?.sync_days ?? 90,
        signature_text: a?.signature_text ?? '',
    });
    const [presetKey, setPresetKey] = useState(() => (a && preset && a.imap_host !== preset.imap.host ? 'custom' : preset?.key ?? 'custom'));
    const [testing, setTesting] = useState(false);
    const [shownTest, setShownTest] = useState(null);

    const open = account !== null;
    const usernameWarn = form.data.username && !form.data.username.includes('@') ? 'Usually the full email address.' : null;
    const set = (k, v) => form.setData(k, v);
    const setServer = (k, v) => { set(k, v); setPresetKey('custom'); };
    const choosePreset = (key) => {
        setPresetKey(key);
        const p = setup.presets.find((x) => x.key === key);
        if (p) form.setData((d) => ({ ...d, imap_host: p.imap.host, imap_port: p.imap.port, imap_security: p.imap.security, smtp_host: p.smtp?.host ?? '', smtp_port: p.smtp?.port ?? 465, smtp_security: p.smtp?.security ?? 'ssl' }));
    };
    const close = () => { if (form.processing) return; form.reset(); form.clearErrors(); setShownTest(null); onClose(); };
    const submit = (e) => {
        e.preventDefault();
        const opts = { ...keep, onSuccess: () => { form.reset('password'); setShownTest(null); onClose(); } };
        if (isNew) form.post(routes.store, opts);
        else form.put(`${routes.store}/${a.id}`, opts);
    };
    const runTest = () => {
        setShownTest(null);
        router.post(routes.test, { ...form.data, account_id: a?.id ?? null }, {
            ...keep,
            onSuccess: (page) => setShownTest(page.props.test ?? null),
            onStart: () => setTesting(true),
            onFinish: () => setTesting(false),
            onError: (errors) => form.setError(errors),
        });
    };
    const chosen = setup.presets.find((x) => x.key === presetKey);

    return (
        <Modal
            open={open}
            onClose={close}
            onSubmit={submit}
            icon={isNew ? Plug : Wrench}
            title={isNew ? 'Connect a mailbox' : `Settings for ${a?.email_address ?? ''}`}
            description="The portal reads this mailbox over IMAP and keeps it in step with webmail."
            footer={
                <>
                    <Button type="button" variant="outline" className="mr-auto" onClick={runTest} disabled={testing || form.processing}>
                        {testing ? <><LoaderCircle className="animate-spin" aria-hidden />Testing…</> : 'Test connection'}
                    </Button>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>{form.processing ? <><LoaderCircle className="animate-spin" aria-hidden />Saving…</> : isNew ? 'Connect' : 'Save'}</Button>
                </>
            }
        >
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="email_address" label="Email address" error={form.errors.email_address}>
                    <Input id="email_address" data-autofocus type="email" value={form.data.email_address} autoComplete="off"
                        onChange={(e) => { const v = e.target.value; form.setData((d) => ({ ...d, email_address: v, username: d.username === d.email_address || d.username === '' ? v : d.username })); }} />
                </Field>
                <Field id="display_name" label="Name shown to recipients" error={form.errors.display_name}>
                    <Input id="display_name" value={form.data.display_name} onChange={(e) => set('display_name', e.target.value)} />
                </Field>
                <Field id="username" label="Username" error={form.errors.username} hint={usernameWarn ?? 'Usually the full email address.'}>
                    <Input id="username" value={form.data.username} autoComplete="off" onChange={(e) => set('username', e.target.value)} />
                </Field>
                <Field id="password" label={isNew ? 'Password' : 'New password (leave empty to keep)'} error={form.errors.password} hint="Stored encrypted. Never shown again, not even to administrators.">
                    <div className="relative">
                        <KeyRound size={15} aria-hidden className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-muted-foreground" />
                        <Input id="password" type="password" className="pl-9" value={form.data.password} autoComplete="new-password" onChange={(e) => set('password', e.target.value)} />
                    </div>
                </Field>
            </div>

            <div className="mt-5 rounded-xl bg-muted/60 p-4">
                <Field id="preset" label="Mail host">
                    <Select id="preset" value={presetKey} onChange={(e) => choosePreset(e.target.value)}>
                        {setup.presets.map((p) => <option key={p.key} value={p.key}>{p.label}</option>)}
                        <option value="custom">Custom</option>
                    </Select>
                </Field>
                {chosen?.note && <p className="mt-2 text-xs text-muted-foreground">{chosen.note}</p>}
                <div className="mt-4 grid gap-4 sm:grid-cols-[minmax(0,1fr)_90px_130px]">
                    <Field id="imap_host" label="Incoming server (IMAP)" error={form.errors.imap_host}>
                        <Input id="imap_host" className="font-mono text-[13px]" value={form.data.imap_host} onChange={(e) => setServer('imap_host', e.target.value)} />
                    </Field>
                    <Field id="imap_port" label="Port" error={form.errors.imap_port}>
                        <Select id="imap_port" value={form.data.imap_port} onChange={(e) => { const port = Number(e.target.value); form.setData((d) => ({ ...d, imap_port: port, imap_security: port === 143 ? 'starttls' : 'ssl' })); setPresetKey('custom'); }}>
                            <option value={993}>993</option><option value={143}>143</option>
                        </Select>
                    </Field>
                    <Field id="imap_security" label="Encryption" error={form.errors.imap_security}>
                        <Input id="imap_security" readOnly value={SECURITY[form.data.imap_security]} className="bg-card" />
                    </Field>
                </div>
                <div className="mt-4 grid gap-4 sm:grid-cols-[minmax(0,1fr)_90px_130px]">
                    <Field id="smtp_host" label="Outgoing server (SMTP)" error={form.errors.smtp_host}>
                        <Input id="smtp_host" className="font-mono text-[13px]" value={form.data.smtp_host} placeholder="Leave empty to only read" onChange={(e) => setServer('smtp_host', e.target.value)} />
                    </Field>
                    <Field id="smtp_port" label="Port" error={form.errors.smtp_port}>
                        <Select id="smtp_port" value={form.data.smtp_port} onChange={(e) => { const port = Number(e.target.value); form.setData((d) => ({ ...d, smtp_port: port, smtp_security: port === 587 ? 'starttls' : 'ssl' })); setPresetKey('custom'); }}>
                            <option value={465}>465</option><option value={587}>587</option>
                        </Select>
                    </Field>
                    <Field id="smtp_security" label="Encryption" error={form.errors.smtp_security}>
                        <Input id="smtp_security" readOnly value={SECURITY[form.data.smtp_security]} className="bg-card" />
                    </Field>
                </div>
                <p className="mt-2 text-xs text-muted-foreground">Certificates are always checked. Only public server names are accepted. Sending uses the same username and password.</p>
            </div>

            <div className="mt-5 grid gap-4 sm:grid-cols-2">
                <Field id="sync_days" label="Mail to bring in" error={form.errors.sync_days}>
                    <Select id="sync_days" value={form.data.sync_days} onChange={(e) => set('sync_days', Number(e.target.value))}>
                        {setup.windows.map((w) => <option key={w.value} value={w.value}>{w.label}</option>)}
                    </Select>
                </Field>
                <Field id="signature_text" label="Signature" error={form.errors.signature_text} hint="Added below what you write, above the quoted message. Swapped when you change the From mailbox." className="sm:col-span-2">
                    <Textarea id="signature_text" rows={3} value={form.data.signature_text} onChange={(e) => set('signature_text', e.target.value)} />
                </Field>
            </div>

            {shownTest && (
                <div role="status" className={`mt-5 flex gap-2 rounded-lg px-3 py-2 text-sm ${shownTest.receiving.ok ? 'bg-flag-ok-bg text-flag-ok' : 'bg-flag-high-bg text-flag-high'}`}>
                    {shownTest.receiving.ok ? <CheckCircle2 size={16} className="mt-0.5 shrink-0" aria-hidden /> : <CircleAlert size={16} className="mt-0.5 shrink-0" aria-hidden />}
                    <span><strong>Receiving:</strong> {shownTest.receiving.message}</span>
                </div>
            )}
            {shownTest?.sending && (
                <div role="status" className={`mt-2 flex gap-2 rounded-lg px-3 py-2 text-sm ${shownTest.sending.ok ? 'bg-flag-ok-bg text-flag-ok' : 'bg-flag-high-bg text-flag-high'}`}>
                    {shownTest.sending.ok ? <CheckCircle2 size={16} className="mt-0.5 shrink-0" aria-hidden /> : <CircleAlert size={16} className="mt-0.5 shrink-0" aria-hidden />}
                    <span><strong>Sending:</strong> {shownTest.sending.message}</span>
                </div>
            )}
        </Modal>
    );
}
