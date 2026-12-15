import { router, useForm } from '@inertiajs/react';
import { MailCheck, Trash2 } from 'lucide-react';
import { useState } from 'react';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field, Segmented } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { MonitorState } from '@/components/admin/MonitorBits';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { ago, dateTime } from '@/lib/format';

// Weekly test messages: for a client who agreed in writing, one clearly
// labelled enquiry goes through their form each week and the site's reply
// e-mail is looked for in the monitor inbox. The popup that sets one up and
// the row on the site page's Forms card.

const when = (iso) => new Date(iso).toLocaleString('en-GB', { weekday: 'long', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });

export function TestMessageDialog({ open, onClose, storeUrl, defaults, site }) {
    const form = useForm({ format: 'json', how: '', agreed_by: '', ...defaults });
    const close = () => {
        if (form.processing) return;
        form.reset();
        form.clearErrors();
        onClose();
    };
    const save = (e) => {
        e.preventDefault();
        form.post(storeUrl, { preserveScroll: true, onSuccess: () => { form.reset(); onClose(); } });
    };
    const err = form.errors;

    return (
        <Modal
            open={open}
            onClose={close}
            onSubmit={save}
            icon={MailCheck}
            title="Weekly test message"
            description={`Once a week a clearly labelled test enquiry goes through a form on ${site}, and we check the website's reply e-mail arrives. Only with the client's written OK.`}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing}>{form.processing ? 'Saving…' : 'Set up the test'}</Button>
                </>
            }
        >
            <Field id="t-name" label="Name" error={err.name}>
                <Input id="t-name" className="h-10" value={form.data.name} onChange={(e) => form.setData('name', e.target.value)} data-autofocus />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="t-target" label="Address the form sends to" hint="The form's own address, not the page" error={err.target}>
                    <Input id="t-target" type="url" className="h-10" value={form.data.target} onChange={(e) => form.setData('target', e.target.value)} />
                </Field>
                <Field id="t-page" label="Page the form is on" error={err.page}>
                    <Input id="t-page" type="url" className="h-10" value={form.data.page ?? ''} onChange={(e) => form.setData('page', e.target.value)} />
                </Field>
            </div>
            <Segmented name="format" label="Sent as" value={form.data.format} onChange={(v) => form.setData('format', v)} options={[['json', 'JSON'], ['form', 'Form fields']]} />
            <Field
                id="t-fields"
                label="What is sent"
                hint="One field per line: name = value. {mailbox} is the monitor inbox, {ref} the test's reference; keep {ref} in the subject or message so the reply e-mail can be found."
                error={err.fields}
            >
                <Textarea id="t-fields" rows={6} className="font-mono text-xs" value={form.data.fields} onChange={(e) => form.setData('fields', e.target.value)} />
            </Field>
            <fieldset className="grid gap-4 rounded-xl bg-muted/50 p-4 sm:grid-cols-2">
                <legend className="sr-only">The client's OK</legend>
                <p className="text-sm sm:col-span-2"><span className="font-medium">The client's OK.</span> <span className="text-muted-foreground">Kept with the test and shown in its record.</span></p>
                <Field id="t-agreed-by" label="Who agreed" error={err.agreed_by}>
                    <Input id="t-agreed-by" className="h-10 bg-background" value={form.data.agreed_by} onChange={(e) => form.setData('agreed_by', e.target.value)} />
                </Field>
                <Field id="t-agreed-on" label="On" error={err.agreed_on}>
                    <Input id="t-agreed-on" type="date" className="h-10 bg-background" value={form.data.agreed_on} onChange={(e) => form.setData('agreed_on', e.target.value)} />
                </Field>
                <Field id="t-how" label="How" hint="For example: WhatsApp message, e-mail" error={err.how} className="sm:col-span-2">
                    <Input id="t-how" className="h-10 bg-background" value={form.data.how} onChange={(e) => form.setData('how', e.target.value)} />
                </Field>
            </fieldset>
        </Modal>
    );
}

export function TestRow({ m, onRemove }) {
    const t = m.test;
    const consent = t.consent ?? {};
    return (
        <li className="flex flex-wrap items-start gap-x-4 gap-y-2 border-b border-hairline px-[18px] py-3 last:border-0">
            <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium">{m.name}</span>
                    <MonitorState state={m.state} />
                </div>
                <div className="text-xs text-muted-foreground [overflow-wrap:anywhere]">
                    Weekly test message · {t.page ?? m.target}
                    {consent.agreed_by && ` · OK from ${consent.agreed_by}${consent.agreed_on ? `, ${new Date(`${consent.agreed_on}T00:00:00`).toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' })}` : ''}${consent.how ? ` (${consent.how})` : ''}`}
                </div>
                <div className="mt-1.5 text-sm"><TestLine m={m} /></div>
            </div>
            <Button type="button" size="sm" variant="ghost" className="text-muted-foreground" onClick={() => onRemove(m)} aria-label={`Stop ${m.name}`}>
                <Trash2 aria-hidden /><span className="hidden sm:inline">Stop</span>
            </Button>
        </li>
    );
}

function TestLine({ m }) {
    const t = m.test;
    const next = t.next_at && <span className="block text-xs text-muted-foreground">Next test {when(t.next_at)}.</span>;
    if (m.state === 'off') return <span className="text-muted-foreground">Paused with the site</span>;
    if (!m.last_checked_at) return <span className="text-muted-foreground">First test {t.next_at ? when(t.next_at) : 'soon'}</span>;
    if (m.error) {
        return (
            <span className={m.state === 'degraded' ? 'text-sev-medium' : 'text-flag-high'}>
                {m.state === 'degraded' ? 'Not sent' : 'Failed'} {ago(m.last_checked_at)}: {m.error}
                {next}
            </span>
        );
    }
    const secs = t.arrived_after_seconds;
    return (
        <span title={dateTime(m.last_checked_at)}>
            Passed {ago(m.last_checked_at)}{secs != null && `: the reply e-mail arrived after ${secs < 90 ? `${secs} seconds` : `${Math.round(secs / 60)} minutes`}`}{t.reference && ` (${t.reference})`}
            {next}
        </span>
    );
}

export function RemoveTestDialog({ test, onClose }) {
    const [busy, setBusy] = useState(false);
    return (
        <ConfirmDialog
            open={!!test}
            title={`Stop ${test?.name ?? 'the weekly test message'}?`}
            confirmLabel="Stop the test"
            busy={busy}
            onCancel={onClose}
            onConfirm={() => router.delete(test.test.destroy, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); onClose(); } })}
        >
            <p>No more test messages go out and its history is deleted. To start again you set it up anew, with the client's OK.</p>
        </ConfirmDialog>
    );
}
