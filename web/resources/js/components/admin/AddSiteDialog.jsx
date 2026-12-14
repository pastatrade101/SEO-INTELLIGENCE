import { useForm } from '@inertiajs/react';
import { FileText, Globe, House, LoaderCircle, Map as MapIcon, Network, Plus, ShieldCheck } from 'lucide-react';
import { useState } from 'react';
import { Field, PlanCards, Segmented } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { every } from '@/components/admin/MonitorBits';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';

const CHECKS = [
    ['http', House, 'Home page'],
    ['ssl', ShieldCheck, 'Certificate'],
    ['dns', Network, 'DNS records'],
    ['robots', FileText, 'robots.txt'],
    ['sitemap', MapIcon, 'Sitemap'],
];

// The "Add a site" popup on the status board.
export default function AddSiteDialog({ open, onClose, clients, plans, intervals, store }) {
    const form = useForm({ url: '', client_id: '', client_name: '', plan_id: plans[0]?.id ?? '', status: 'active', renews_on: '' });
    const [mode, setMode] = useState('new');
    const existing = mode === 'existing' && clients.length > 0;
    const plan = plans.find((p) => p.id === form.data.plan_id);
    const clientError = form.errors.client_name || form.errors.client_id;

    const close = () => {
        if (form.processing) return;
        form.reset();
        form.clearErrors();
        setMode('new');
        onClose();
    };
    const submit = (e) => {
        e.preventDefault();
        form.transform((d) => ({
            ...d,
            client_id: existing && d.client_id !== '' ? d.client_id : null,
            client_name: existing ? null : d.client_name,
            plan_id: d.plan_id === '' ? null : d.plan_id,
            renews_on: d.renews_on || null,
        }));
        form.post(store, { preserveState: true, preserveScroll: true });
    };

    return (
        <Modal
            open={open}
            onClose={close}
            onSubmit={submit}
            icon={Plus}
            title="Add a client site"
            description="Type the address. The monitor follows redirects to where the site really answers."
            footer={
                <>
                    <p className="mr-auto hidden text-xs text-muted-foreground sm:block">Alerts go only to you. The client hears nothing.</p>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>
                        {form.processing ? <><LoaderCircle className="animate-spin" aria-hidden />Checking…</> : 'Start watching'}
                    </Button>
                </>
            }
        >
            <Field id="url" label="Website address" error={form.errors.url} hint="A domain or a full address, like key2africasafaris.com">
                <div className="relative">
                    <Globe size={17} aria-hidden className="pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-muted-foreground" />
                    <Input
                        id="url"
                        data-autofocus
                        className="h-12 pl-10 font-mono text-[15px]"
                        value={form.data.url}
                        onChange={(e) => form.setData('url', e.target.value)}
                        placeholder="example.com"
                        inputMode="url"
                        autoComplete="off"
                        autoCapitalize="none"
                        spellCheck={false}
                        aria-invalid={form.errors.url ? true : undefined}
                    />
                </div>
            </Field>

            <div>
                {clients.length > 0 ? (
                    <Segmented name="client-mode" label="Client" value={mode} onChange={setMode} options={[['new', 'New client'], ['existing', 'Existing client']]} />
                ) : (
                    <label htmlFor="client_name" className="text-sm font-medium">Client</label>
                )}
                <div className="mt-2">
                    {existing ? (
                        <Select id="client_id" aria-label="Existing client" className="w-full" value={form.data.client_id} onChange={(e) => form.setData('client_id', e.target.value === '' ? '' : Number(e.target.value))}>
                            <option value="">Pick a client…</option>
                            {clients.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
                        </Select>
                    ) : (
                        <Input id="client_name" aria-label="New client's name" value={form.data.client_name} onChange={(e) => form.setData('client_name', e.target.value)} placeholder="Business name, e.g. Key2Africa Safaris" aria-invalid={clientError ? true : undefined} />
                    )}
                </div>
                {clientError && <p className="mt-1.5 text-xs text-flag-high">{clientError}</p>}
            </div>

            <PlanCards plans={plans} value={form.data.plan_id} onChange={(v) => form.setData('plan_id', v)} error={form.errors.plan_id} />

            <div className="grid gap-4 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-start">
                <Segmented name="status" label="Start as" value={form.data.status} onChange={(v) => form.setData('status', v)} options={[['active', 'Active'], ['trial', 'Trial']]} />
                <Field id="renews_on" label="Plan renews on" hint="Optional" error={form.errors.renews_on}>
                    <Input id="renews_on" type="date" className="h-10" value={form.data.renews_on} onChange={(e) => form.setData('renews_on', e.target.value)} />
                </Field>
            </div>

            <div className="rounded-xl border border-border bg-muted/40 p-4">
                <p className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">What the monitor checks</p>
                <ul className="mt-3 grid gap-x-6 gap-y-2.5 sm:grid-cols-2">
                    {CHECKS.map(([kind, Icon, label]) => (
                        <li key={kind} className="flex items-center gap-2.5 text-sm">
                            <span className="grid size-7 shrink-0 place-items-center rounded-lg border border-border bg-card"><Icon size={14} aria-hidden /></span>
                            <span className="flex-1">{label}</span>
                            <span className="text-xs text-muted-foreground tabular-nums">{every(kind === 'http' ? (plan?.http_interval_seconds ?? 300) : intervals[kind])}</span>
                        </li>
                    ))}
                </ul>
                <p className="mt-3 text-xs text-muted-foreground">A failure has to repeat before it counts, so one slow moment does not set off an alert.</p>
            </div>
        </Modal>
    );
}
