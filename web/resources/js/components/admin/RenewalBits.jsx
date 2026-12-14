import { router, useForm } from '@inertiajs/react';
import { CalendarCheck, CalendarPlus, Pencil, Trash2 } from 'lucide-react';
import { useState } from 'react';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field, Segmented } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';

// Renewals: the days-left badge and the add, edit and "renewed" popups,
// shared by the Renewals page and a site's page.

const TONE = { bad: 'high', warn: 'medium', ok: 'ok', none: 'default' };

export const day = (d) => (d ? new Date(`${d}T00:00:00`).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' }) : '–');

export function Standing({ row }) {
    return <Badge variant={TONE[row.tone] ?? 'default'} className="whitespace-nowrap">{row.standing}</Badge>;
}

// Where a date comes from, in a few words.
export function Source({ row }) {
    if (row.auto_error) return <span className="text-flag-high">{row.auto_error}</span>;
    if (row.auto) return <span>{row.kind === 'ssl' ? 'Read from the certificate' : 'Looked up at the registry'}</span>;
    if (row.kind === 'plan') return <span>Plan date on the site</span>;
    return <span>Typed in{row.auto_renews ? ' · renews automatically' : ''}</span>;
}

const toISO = (d) => d.toISOString().slice(0, 10);
function nextDate(row) {
    const base = row.expires_on && row.expires_on >= toISO(new Date()) ? new Date(`${row.expires_on}T00:00:00Z`) : new Date();
    const d = new Date(Date.UTC(base.getUTCFullYear(), base.getUTCMonth(), base.getUTCDate()));
    if (row.kind === 'plan') d.setUTCMonth(d.getUTCMonth() + 1);
    else d.setUTCFullYear(d.getUTCFullYear() + 1);
    return toISO(d);
}

const yesNo = [['yes', 'Yes'], ['no', 'No']];

export function AddRenewalDialog({ open, onClose, sites, kinds, store, preset }) {
    const form = useForm({ client_site_id: preset?.site ?? sites[0]?.id ?? '', kind: preset?.kind ?? 'hosting', expires_on: '', provider: '', label: '', auto_renews: false, notes: '' });
    const close = () => { if (form.processing) return; form.reset(); form.clearErrors(); onClose(); };
    const submit = (e) => {
        e.preventDefault();
        form.post(store, { preserveState: true, preserveScroll: true, onSuccess: () => { form.reset(); onClose(); } });
    };
    const site = sites.find((s) => String(s.id) === String(form.data.client_site_id));

    return (
        <Modal
            open={open}
            onClose={close}
            onSubmit={submit}
            icon={CalendarPlus}
            title="Add a renewal date"
            description="Hosting, e-mail hosting, or a domain the registry cannot look up (.tz). Reminders go to you before the date."
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>{form.processing ? 'Saving…' : 'Save date'}</Button>
                </>
            }
        >
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="rn-site" label="Site" error={form.errors.client_site_id}>
                    <Select id="rn-site" className="w-full" value={form.data.client_site_id} onChange={(e) => form.setData('client_site_id', e.target.value)}>
                        {sites.map((s) => <option key={s.id} value={s.id}>{s.host}</option>)}
                    </Select>
                </Field>
                <Field id="rn-kind" label="What" error={form.errors.kind}>
                    <Select id="rn-kind" className="w-full" value={form.data.kind} onChange={(e) => form.setData('kind', e.target.value)}>
                        {Object.entries(kinds).map(([k, label]) => <option key={k} value={k}>{label}</option>)}
                    </Select>
                </Field>
            </div>
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="rn-date" label="Expires on" error={form.errors.expires_on}>
                    <Input id="rn-date" data-autofocus type="date" className="h-10" value={form.data.expires_on} onChange={(e) => form.setData('expires_on', e.target.value)} />
                </Field>
                <Field id="rn-provider" label="Company" hint="Who you pay, e.g. Hostinger" error={form.errors.provider}>
                    <Input id="rn-provider" value={form.data.provider} onChange={(e) => form.setData('provider', e.target.value)} />
                </Field>
            </div>
            <Field id="rn-label" label="Name" hint={`Optional, e.g. "Business hosting" or the e-mail domain${site ? ` for ${site.host}` : ''}`} error={form.errors.label}>
                <Input id="rn-label" value={form.data.label} onChange={(e) => form.setData('label', e.target.value)} />
            </Field>
            <Segmented name="rn-auto" label="Renews automatically (card on file)" value={form.data.auto_renews ? 'yes' : 'no'} onChange={(v) => form.setData('auto_renews', v === 'yes')} options={yesNo} />
            <Field id="rn-notes" label="Notes" hint="Account, who pays, anything to remember" error={form.errors.notes}>
                <Textarea id="rn-notes" rows={2} value={form.data.notes} onChange={(e) => form.setData('notes', e.target.value)} />
            </Field>
        </Modal>
    );
}

export function EditRenewalDialog({ row, onClose }) {
    const form = useForm({ label: row.label ?? '', provider: row.provider ?? '', expires_on: row.expires_on ?? '', auto_renews: row.auto_renews, notes: row.notes ?? '' });
    const [removing, setRemoving] = useState(false);
    const [busy, setBusy] = useState(false);
    const close = () => !form.processing && onClose();
    const locked = row.kind === 'ssl' || row.auto;
    const submit = (e) => {
        e.preventDefault();
        form.transform((d) => {
            const out = { ...d };
            if (locked) delete out.expires_on;
            return out;
        });
        form.put(row.update, { preserveState: true, preserveScroll: true, onSuccess: onClose });
    };

    return (
        <>
            <Modal
                open={!removing}
                onClose={close}
                onSubmit={submit}
                icon={Pencil}
                title={`${row.kind_label} · ${row.site.host}`}
                description={row.site.client}
                footer={
                    <>
                        {row.destroy && <Button type="button" variant="ghost" className="mr-auto text-flag-high" onClick={() => setRemoving(true)}><Trash2 aria-hidden />Remove</Button>}
                        <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                        <Button type="submit" disabled={form.processing || !form.isDirty}>{form.processing ? 'Saving…' : 'Save'}</Button>
                    </>
                }
            >
                <div className="grid gap-4 sm:grid-cols-2">
                    <Field id="ed-date" label="Expires on" hint={locked ? (row.kind === 'ssl' ? 'Read from the certificate twice a day' : 'Looked up at the registry every day') : null} error={form.errors.expires_on}>
                        <Input id="ed-date" type="date" className="h-10" disabled={locked} value={form.data.expires_on} onChange={(e) => form.setData('expires_on', e.target.value)} />
                    </Field>
                    <Field id="ed-provider" label="Company" error={form.errors.provider}>
                        <Input id="ed-provider" data-autofocus value={form.data.provider} onChange={(e) => form.setData('provider', e.target.value)} />
                    </Field>
                </div>
                {row.kind !== 'ssl' && row.kind !== 'domain' && (
                    <Field id="ed-label" label="Name" error={form.errors.label}>
                        <Input id="ed-label" value={form.data.label} onChange={(e) => form.setData('label', e.target.value)} />
                    </Field>
                )}
                {row.kind !== 'plan' && <Segmented name="ed-auto" label="Renews automatically (card on file)" value={form.data.auto_renews ? 'yes' : 'no'} onChange={(v) => form.setData('auto_renews', v === 'yes')} options={yesNo} />}
                <Field id="ed-notes" label="Notes" error={form.errors.notes}>
                    <Textarea id="ed-notes" rows={2} value={form.data.notes} onChange={(e) => form.setData('notes', e.target.value)} />
                </Field>
            </Modal>
            <ConfirmDialog
                open={removing}
                title={`Remove ${row.kind_label.toLowerCase()} for ${row.site.host}?`}
                confirmLabel="Remove"
                busy={busy}
                onCancel={() => setRemoving(false)}
                onConfirm={() => router.delete(row.destroy, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); onClose(); } })}
            >
                <p>{row.kind === 'plan' ? 'The plan date is cleared on the site too.' : 'Its reminders stop. You can add it again later.'}</p>
            </ConfirmDialog>
        </>
    );
}

export function RenewedDialog({ row, onClose }) {
    const form = useForm({ expires_on: nextDate(row) });
    const close = () => !form.processing && onClose();
    const submit = (e) => {
        e.preventDefault();
        form.post(row.renewed, { preserveState: true, preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Modal
            open
            narrow
            onClose={close}
            onSubmit={submit}
            icon={CalendarCheck}
            title={`${row.kind_label} renewed`}
            description={`${row.site.host} · ${row.site.client}`}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>{form.processing ? 'Saving…' : 'Mark as renewed'}</Button>
                </>
            }
        >
            <Field id="rw-date" label="New end date" hint={row.kind === 'domain' ? 'The registry shows the new date within a day; this one stands until then.' : 'Reminders start again from this date.'} error={form.errors.expires_on}>
                <Input id="rw-date" data-autofocus type="date" className="h-10" value={form.data.expires_on} onChange={(e) => form.setData('expires_on', e.target.value)} />
            </Field>
        </Modal>
    );
}

// Row buttons: Renewed (not for certificates) and Edit.
export function RenewalActions({ row, onRenewed, onEdit }) {
    return (
        <div className="flex justify-end gap-1.5">
            {row.renewed && <Button size="sm" variant="outline" onClick={() => onRenewed(row)}><CalendarCheck aria-hidden />Renewed</Button>}
            <Button size="sm" variant="ghost" onClick={() => onEdit(row)} aria-label={`Edit ${row.kind_label} for ${row.site.host}`}><Pencil aria-hidden /></Button>
        </div>
    );
}
