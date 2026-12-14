import { useForm } from '@inertiajs/react';
import { BadgeDollarSign, Pencil } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import { Field, fee, Segmented } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { every } from '@/components/admin/MonitorBits';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { num } from '@/lib/format';

function PlanDialog({ plan, intervals, onClose }) {
    const form = useForm({ name: plan.name, monthly_fee: plan.monthly_fee ?? '', currency: plan.currency, http_interval_seconds: plan.http_interval_seconds, active: plan.active });
    const close = () => !form.processing && onClose();
    const submit = (e) => {
        e.preventDefault();
        form.transform((d) => ({ ...d, monthly_fee: d.monthly_fee === '' ? null : d.monthly_fee }));
        form.put(plan.update, { preserveState: true, preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Modal
            open
            narrow
            onClose={close}
            onSubmit={submit}
            icon={BadgeDollarSign}
            title={`Edit ${plan.name}`}
            description={plan.sites > 0 ? `${num(plan.sites)} ${plan.sites === 1 ? 'site is' : 'sites are'} on this plan. A new check interval applies to them at once.` : 'No sites on this plan yet.'}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing || !form.isDirty}>{form.processing ? 'Saving…' : 'Save'}</Button>
                </>
            }
        >
            <Field id="name" label="Name" error={form.errors.name}>
                <Input id="name" data-autofocus value={form.data.name} onChange={(e) => form.setData('name', e.target.value)} />
            </Field>
            <div className="grid grid-cols-[minmax(0,1fr)_6rem] gap-4">
                <Field id="monthly_fee" label="Monthly fee" hint="Leave empty until you set a price" error={form.errors.monthly_fee}>
                    <Input id="monthly_fee" type="number" min="0" step="1000" inputMode="numeric" value={form.data.monthly_fee} onChange={(e) => form.setData('monthly_fee', e.target.value)} placeholder="Not set" />
                </Field>
                <Field id="currency" label="Currency" error={form.errors.currency}>
                    <Input id="currency" className="uppercase" maxLength={3} value={form.data.currency} onChange={(e) => form.setData('currency', e.target.value)} />
                </Field>
            </div>
            <Field id="interval" label="Home page checked" error={form.errors.http_interval_seconds}>
                <Select id="interval" className="w-full" value={form.data.http_interval_seconds} onChange={(e) => form.setData('http_interval_seconds', Number(e.target.value))}>
                    {intervals.map((s) => <option key={s} value={s}>{every(s)}</option>)}
                </Select>
            </Field>
            <Segmented name="active" label="Offer this plan for new sites" value={form.data.active ? 'yes' : 'no'} onChange={(v) => form.setData('active', v === 'yes')} options={[['yes', 'Offered'], ['no', 'Retired']]} />
        </Modal>
    );
}

// Plans: the tiers sold to clients. Changing how often the home page is
// checked updates every site on the plan.
export default function Plans({ plans, intervals, monthly_total }) {
    const [editing, setEditing] = useState(null);
    const totals = Object.entries(monthly_total);

    return (
        <AdminLayout title="Plans" active="plans">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Client sites</p>
                        <h1>Plans</h1>
                    </div>
                    {totals.length > 0 && (
                        <div className="flex-col items-end text-right">
                            <span className="text-xs text-muted-foreground">Monthly, active and trial sites</span>
                            {totals.map(([cur, sum]) => <strong key={cur} className="text-xl font-semibold tabular-nums">{cur} {num(sum)}</strong>)}
                        </div>
                    )}
                </div>
                <p className="mt-2">Names and prices are only shown here. Billing stays outside the app.</p>
            </header>
            <Card>
                <ul>
                    {plans.map((p) => (
                        <li key={p.id} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1 border-b border-hairline px-4 py-3.5 last:border-0 sm:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_minmax(0,1fr)_auto]">
                            <div className="min-w-0">
                                <div className="flex items-center gap-2 font-medium">{p.name}{!p.active && <Badge variant="outline">Retired</Badge>}</div>
                                <div className="text-xs text-muted-foreground">{num(p.sites)} {p.sites === 1 ? 'site' : 'sites'}</div>
                            </div>
                            <div className="order-3 col-span-2 text-sm tabular-nums sm:order-none sm:col-span-1">{p.monthly_fee != null ? fee(p) : <span className="text-muted-foreground">Price not set</span>}</div>
                            <div className="order-4 col-span-2 text-sm text-muted-foreground sm:order-none sm:col-span-1">Home page {every(p.http_interval_seconds)}</div>
                            <Button size="sm" variant="outline" onClick={() => setEditing(p)}><Pencil aria-hidden />Edit</Button>
                        </li>
                    ))}
                </ul>
            </Card>
            {editing && <PlanDialog key={editing.id} plan={editing} intervals={intervals} onClose={() => setEditing(null)} />}
        </AdminLayout>
    );
}
