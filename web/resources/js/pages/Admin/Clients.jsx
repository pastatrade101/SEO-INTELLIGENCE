import { Link, useForm } from '@inertiajs/react';
import { Building2, Mail, Pencil, Phone } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import { Field } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';

function ClientDialog({ client, onClose }) {
    const form = useForm({
        name: client.name, contact_name: client.contact_name ?? '', contact_email: client.contact_email ?? '', contact_phone: client.contact_phone ?? '',
        report_emails: client.report_emails ?? '', report_language: client.report_language, notes: client.notes ?? '',
    });
    const close = () => !form.processing && onClose();
    const submit = (e) => { e.preventDefault(); form.put(client.update, { preserveState: true, preserveScroll: true, onSuccess: onClose }); };
    const input = (key, props = {}) => <Input id={key} value={form.data[key]} onChange={(e) => form.setData(key, e.target.value)} aria-invalid={form.errors[key] ? true : undefined} {...props} />;

    return (
        <Modal
            open
            onClose={close}
            onSubmit={submit}
            icon={Building2}
            title={`Edit ${client.name}`}
            description="Contacts stay private to this admin area."
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing || !form.isDirty}>{form.processing ? 'Saving…' : 'Save'}</Button>
                </>
            }
        >
            <Field id="name" label="Client name" error={form.errors.name}>{input('name', { 'data-autofocus': true })}</Field>
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="contact_name" label="Contact person" error={form.errors.contact_name}>{input('contact_name')}</Field>
                <Field id="contact_phone" label="Contact phone" error={form.errors.contact_phone}>{input('contact_phone', { type: 'tel', placeholder: '+255…' })}</Field>
            </div>
            <Field id="contact_email" label="Contact e-mail" error={form.errors.contact_email}>{input('contact_email', { type: 'email' })}</Field>
            <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_10rem]">
                <Field id="report_emails" label="Monthly report goes to" hint="Separate addresses with commas" error={form.errors.report_emails}>{input('report_emails', { placeholder: 'owner@example.com, manager@example.com' })}</Field>
                <Field id="report_language" label="Report language">
                    <Select id="report_language" className="w-full" value={form.data.report_language} onChange={(e) => form.setData('report_language', e.target.value)}>
                        <option value="en">English</option>
                        <option value="sw">Kiswahili</option>
                    </Select>
                </Field>
            </div>
            <Field id="notes" label="Notes" error={form.errors.notes}>
                <Textarea id="notes" rows={3} value={form.data.notes} onChange={(e) => form.setData('notes', e.target.value)} />
            </Field>
        </Modal>
    );
}

// Maintenance clients: their contacts and who gets the monthly report.
export default function Clients({ clients }) {
    const [editing, setEditing] = useState(null);

    return (
        <AdminLayout title="Clients" active="clients">
            <header className="report-heading admin-heading">
                <p className="report-kicker">Client sites</p>
                <h1>Clients</h1>
                <p className="mt-2">A client is added with its first site. Contacts stay private to this admin area.</p>
            </header>
            <Card>
                {clients.length === 0 ? <p className="px-4 py-6 text-sm text-muted-foreground">No clients yet. Add a site on the status board to create one.</p> : (
                    <ul>
                        {clients.map((c) => (
                            <li key={c.id} className="grid gap-x-4 gap-y-2 border-b border-hairline px-4 py-3.5 last:border-0 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] sm:items-center">
                                <div className="min-w-0">
                                    <div className="font-medium">{c.name}</div>
                                    <div className="mt-0.5 flex flex-wrap gap-x-2 text-xs">
                                        {c.sites.map((s) => <Link key={s.host} href={s.link} className="text-primary underline-offset-4 hover:underline">{s.host.replace(/^www\./, '')}</Link>)}
                                    </div>
                                </div>
                                <div className="min-w-0 text-sm">
                                    {c.contact_name && <div>{c.contact_name}</div>}
                                    {c.contact_email && <a href={`mailto:${c.contact_email}`} className="flex items-center gap-1.5 break-all text-primary"><Mail size={13} aria-hidden />{c.contact_email}</a>}
                                    {c.contact_phone && <a href={`tel:${c.contact_phone.replace(/[^+\d]/g, '')}`} className="flex items-center gap-1.5 text-primary"><Phone size={13} aria-hidden />{c.contact_phone}</a>}
                                    {!c.contact_name && !c.contact_email && !c.contact_phone && <span className="text-muted-foreground">No contact yet</span>}
                                </div>
                                <Button size="sm" variant="outline" className="justify-self-start sm:justify-self-end" onClick={() => setEditing(c)}><Pencil aria-hidden />Edit</Button>
                            </li>
                        ))}
                    </ul>
                )}
            </Card>
            {editing && <ClientDialog key={editing.id} client={editing} onClose={() => setEditing(null)} />}
        </AdminLayout>
    );
}
