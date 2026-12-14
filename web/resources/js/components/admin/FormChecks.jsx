import { router } from '@inertiajs/react';
import { Check, FileSearch, LoaderCircle, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import Modal from '@/components/admin/Modal';
import { MonitorState } from '@/components/admin/MonitorBits';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { ago, dateTime } from '@/lib/format';
import { cn } from '@/lib/utils';

// Form checks on a client site: a popup that finds the forms and booking
// widgets on the home and contact pages and watches the ones picked, and
// the rows of the site page's Forms card.

const host = (u) => {
    try {
        return new URL(u).host.replace(/^www\./, '');
    } catch {
        return u;
    }
};
const path = (u) => {
    try {
        const p = new URL(u);
        return p.pathname === '/' ? 'home page' : p.pathname;
    } catch {
        return u;
    }
};

function Fields({ fields, max = 6 }) {
    if (!fields?.length) return null;
    const shown = fields.slice(0, max);
    return (
        <span className="mt-1.5 flex flex-wrap gap-1">
            {shown.map((f) => <span key={f} className="rounded-md bg-muted px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground">{f}</span>)}
            {fields.length > max && <span className="px-1 text-[11px] text-muted-foreground">+{fields.length - max} more</span>}
        </span>
    );
}

export function FindFormsDialog({ open, onClose, scanUrl, storeUrl, site }) {
    const [state, setState] = useState({ loading: false, error: null, pages: [], found: [] });
    const [picked, setPicked] = useState([]);
    const [saving, setSaving] = useState(false);
    const [saveError, setSaveError] = useState(null);

    useEffect(() => {
        if (!open) return;
        let gone = false;
        setState({ loading: true, error: null, pages: [], found: [] });
        setSaveError(null);
        fetch(scanUrl, { headers: { Accept: 'application/json' }, credentials: 'same-origin' })
            .then(async (res) => {
                const body = await res.json().catch(() => ({}));
                if (gone) return;
                if (!res.ok) {
                    setState({ loading: false, error: body.error ?? (res.status === 429 ? 'Too many searches in a minute. Try again shortly.' : 'The pages could not be read.'), pages: [], found: [] });
                    return;
                }
                setState({ loading: false, error: null, pages: body.pages ?? [], found: body.found ?? [] });
                setPicked((body.found ?? []).map((f, i) => (!f.watched ? i : null)).filter((i) => i !== null));
            })
            .catch(() => !gone && setState({ loading: false, error: 'The pages could not be read.', pages: [], found: [] }));
        return () => {
            gone = true;
        };
    }, [open, scanUrl]);

    const toggle = (i) => setPicked((p) => (p.includes(i) ? p.filter((x) => x !== i) : [...p, i]));
    const close = () => !saving && onClose();
    const save = (e) => {
        e.preventDefault();
        const forms = picked.map((i) => state.found[i]).map((f) => ({
            kind: f.kind,
            name: f.name,
            page: f.page,
            selector: f.selector,
            fields: f.fields,
            script: f.script,
            skip_action: !!f.skip_action,
        }));
        router.post(storeUrl, { forms }, {
            preserveScroll: true,
            onStart: () => setSaving(true),
            onFinish: () => setSaving(false),
            onSuccess: () => onClose(),
            onError: (errors) => setSaveError(Object.values(errors)[0] ?? 'Not saved.'),
        });
    };
    const count = picked.length;

    return (
        <Modal
            open={open}
            onClose={close}
            onSubmit={save}
            icon={FileSearch}
            title="Watch forms"
            description={`Forms and booking widgets on the home and contact pages of ${site}. Each is checked every morning; nothing is ever sent.`}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={saving}>Cancel</Button>
                    <Button type="submit" disabled={saving || state.loading || count === 0}>{saving ? 'Saving…' : count === 0 ? 'Watch forms' : count === 1 ? 'Watch 1 form' : `Watch ${count} forms`}</Button>
                </>
            }
        >
            {state.loading && (
                <p className="flex items-center gap-2 py-6 text-sm text-muted-foreground" role="status">
                    <LoaderCircle size={16} aria-hidden className="animate-spin" />Reading the home and contact pages…
                </p>
            )}
            {state.error && <p role="alert" className="rounded-lg bg-flag-high-bg px-3 py-2.5 text-sm text-flag-high">{state.error}</p>}
            {!state.loading && !state.error && (
                <>
                    <p className="text-xs text-muted-foreground">
                        Read: {state.pages.map((p, i) => (
                            <span key={p.url}>{i > 0 && ' · '}{p.label} ({p.status ? (p.status < 400 ? path(p.url) : `HTTP ${p.status}`) : 'did not answer'})</span>
                        ))}
                    </p>
                    {state.found.length === 0 ? (
                        <p className="rounded-lg bg-muted/60 px-3 py-3 text-sm text-muted-foreground">
                            No forms or booking widgets on these pages. Forms that appear only after a click, or that load inside a frame from another site, cannot be checked this way.
                        </p>
                    ) : (
                        <fieldset className="min-w-0">
                            <legend className="sr-only">Forms to watch</legend>
                            <div className="grid gap-2">
                                {state.found.map((f, i) => {
                                    const on = picked.includes(i);
                                    return (
                                        <label
                                            key={`${f.page}-${f.selector}-${f.script}-${i}`}
                                            className={cn(
                                                'flex gap-3 rounded-xl border px-3 py-2.5 transition-colors has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-primary',
                                                f.watched ? 'cursor-default border-border bg-muted/40' : 'cursor-pointer',
                                                on ? 'border-primary bg-muted/50 ring-1 ring-primary' : !f.watched && 'border-border hover:border-muted-foreground/50',
                                            )}
                                        >
                                            <input type="checkbox" className="sr-only" checked={on} disabled={f.watched} onChange={() => toggle(i)} />
                                            <span className={cn('mt-0.5 grid size-4 shrink-0 place-items-center rounded border', on ? 'border-primary bg-primary text-primary-foreground' : 'border-input bg-card', f.watched && 'opacity-40')}>
                                                {on && <Check size={12} strokeWidth={3} aria-hidden />}
                                            </span>
                                            <span className="min-w-0 flex-1">
                                                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                                                    <span className="font-medium">{f.type}</span>
                                                    <span className="text-xs text-muted-foreground">on the {f.where}</span>
                                                    {f.watched && <Badge variant="outline">Already watched</Badge>}
                                                </span>
                                                {f.kind === 'form' ? (
                                                    <>
                                                        <span className="mt-0.5 block text-xs text-muted-foreground [overflow-wrap:anywhere]">
                                                            Sends to {host(f.action)}{path(f.action) !== 'home page' ? path(f.action) : ''}
                                                            {f.token === true && ' · security token issued'}
                                                            {f.token === false && ' · security token empty'}
                                                        </span>
                                                        <Fields fields={f.fields} />
                                                    </>
                                                ) : (
                                                    <span className="mt-0.5 block text-xs text-muted-foreground">Script from {f.script}: checked that it is on the page and loads</span>
                                                )}
                                                {f.note && <span className="mt-1.5 block text-xs text-sev-medium">{f.note}</span>}
                                            </span>
                                        </label>
                                    );
                                })}
                            </div>
                        </fieldset>
                    )}
                    {saveError && <p role="alert" className="text-sm text-flag-high">{saveError}</p>}
                </>
            )}
        </Modal>
    );
}

function FormLine({ m }) {
    const f = m.form;
    if (m.state === 'off') return <span className="text-muted-foreground">Paused with the site</span>;
    if (!m.last_checked_at) return <span className="text-muted-foreground">First check tomorrow morning</span>;
    if (m.error) {
        const left = f.threshold - f.failing_days;
        return (
            <span className="text-flag-high">
                Failed {ago(m.last_checked_at)}: {m.error}
                {m.state !== 'down' && left > 0 && <span className="block text-xs text-muted-foreground">An alert goes out if it fails again {left === 1 ? 'tomorrow' : `${left} more mornings`}.</span>}
            </span>
        );
    }
    return <span title={dateTime(m.last_checked_at)}>Passed {ago(m.last_checked_at)}</span>;
}

export function FormRow({ m, onRemove }) {
    const f = m.form;
    const failingToday = m.state === 'up' && f.failing_days > 0;
    return (
        <li className="flex flex-wrap items-start gap-x-4 gap-y-2 border-b border-hairline px-[18px] py-3 last:border-0">
            <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium">{m.name}</span>
                    {failingToday ? <Badge variant="medium">Failed today</Badge> : <MonitorState state={m.state} />}
                </div>
                <div className="text-xs text-muted-foreground [overflow-wrap:anywhere]">{m.target}{f.script ? ` · script from ${f.script}` : ''}{f.skip_action ? ' · form address not visited' : ''}</div>
                <Fields fields={f.fields} />
                <div className="mt-1.5 text-sm"><FormLine m={m} /></div>
            </div>
            <Button type="button" size="sm" variant="ghost" className="text-muted-foreground" onClick={() => onRemove(m)} aria-label={`Stop watching ${m.name}`}>
                <Trash2 aria-hidden /><span className="hidden sm:inline">Stop watching</span>
            </Button>
        </li>
    );
}

export function RemoveFormDialog({ form, onClose }) {
    const [busy, setBusy] = useState(false);
    return (
        <ConfirmDialog
            open={!!form}
            title={`Stop watching ${form?.name ?? 'this form'}?`}
            confirmLabel="Stop watching"
            busy={busy}
            onCancel={onClose}
            onConfirm={() => router.delete(form.form.destroy, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); onClose(); } })}
        >
            <p>Its daily check stops and its check history is deleted. You can find and watch it again at any time.</p>
        </ConfirmDialog>
    );
}
