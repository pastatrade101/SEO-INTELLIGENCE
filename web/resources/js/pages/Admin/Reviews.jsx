import { router, useForm } from '@inertiajs/react';
import { Check, Copy, EyeOff, Link2, Mail, MessageCircle, Pencil, Plus, Send, Star, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field, Segmented } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { ago, shortDate } from '@/lib/format';

const FILTERS = [
    ['all', 'All'],
    ['submitted', 'Waiting for you'],
    ['published', 'Published'],
    ['sent', 'No review yet'],
    ['hidden', 'Hidden'],
];
const matches = (r, f) => f === 'all' || (f === 'sent' ? ['new', 'opened'].includes(r.status) : r.status === f);

// A soft fill per person, picked from their name, so the list is easy to scan.
const FILLS = ['bg-[#fdebd3] text-[#7a3f00]', 'bg-[#e3f3ef] text-[#0b4741]', 'bg-[#e8ecf8] text-[#2b4a75]', 'bg-[#f6e6ee] text-[#7a2950]', 'bg-[#efeadf] text-[#5b4a1f]'];
const fill = (s) => FILLS[[...(s || '?')].reduce((n, c) => n + c.charCodeAt(0), 0) % FILLS.length];

export function Stars({ rating, size = 15 }) {
    return (
        <span className="inline-flex items-center gap-0.5 text-[#d98a00]" role="img" aria-label={`${rating} of 5 stars`}>
            {[1, 2, 3, 4, 5].map((n) => <Star key={n} size={size} aria-hidden fill={n <= rating ? 'currentColor' : 'none'} className={n <= rating ? '' : 'text-[#d8cfbf]'} />)}
        </span>
    );
}

function copy(text, done) {
    navigator.clipboard?.writeText(text).then(done, () => window.prompt('Copy the link:', text));
}

function message(r, lang) {
    const first = (r.client_name || '').trim().split(/\s+/)[0] || '';
    if (lang === 'sw') {
        return `Habari ${first}, asante kwa kufanya kazi nami${r.project ? ` kwenye ${r.project}` : ''}. Naomba uandike maoni mafupi kuhusu kazi yetu; inachukua kama dakika moja:\n${r.link}\n\nPastory`;
    }
    return `Hi ${first}, thank you for working with me${r.project ? ` on ${r.project}` : ''}. Could you leave a short review of our work? It takes about a minute:\n${r.link}\n\nPastory`;
}

function ShareDialog({ review, onClose }) {
    const [lang, setLang] = useState('en');
    const [copied, setCopied] = useState('');
    const text = message(review, lang);
    const done = (what) => () => { setCopied(what); setTimeout(() => setCopied(''), 2000); };
    const subject = lang === 'sw' ? 'Maoni yako kuhusu kazi yetu' : 'A short review of our work';

    return (
        <Modal
            open
            onClose={onClose}
            icon={Link2}
            title={`Send ${review.client_name} their link`}
            description="The link is theirs alone. Their review waits here until you publish it."
            footer={<Button type="button" onClick={onClose}>Done</Button>}
        >
            <Field id="share-link" label="Review link">
                <div className="flex gap-2">
                    <Input id="share-link" readOnly value={review.link} onFocus={(e) => e.target.select()} className="font-mono" />
                    <Button type="button" variant="outline" onClick={() => copy(review.link, done('link'))} data-autofocus>{copied === 'link' ? <><Check aria-hidden />Copied</> : <><Copy aria-hidden />Copy</>}</Button>
                </div>
            </Field>
            <Segmented name="share-lang" label="Message" value={lang} onChange={setLang} options={[['en', 'English'], ['sw', 'Kiswahili']]} />
            <Textarea readOnly rows={6} value={text} aria-label="Message to send" className="bg-muted" />
            <div className="flex flex-wrap gap-2">
                <Button type="button" asChild><a href={`https://wa.me/?text=${encodeURIComponent(text)}`} target="_blank" rel="noreferrer"><MessageCircle aria-hidden />Send on WhatsApp</a></Button>
                <Button type="button" variant="outline" asChild><a href={`mailto:${review.email ?? ''}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(text)}`}><Mail aria-hidden />Email</a></Button>
                <Button type="button" variant="outline" onClick={() => copy(text, done('text'))}>{copied === 'text' ? <><Check aria-hidden />Copied</> : <><Copy aria-hidden />Copy message</>}</Button>
            </div>
        </Modal>
    );
}

function LinkDialog({ review, store, onClose }) {
    const editing = Boolean(review);
    const form = useForm({
        client_name: review?.client_name ?? '',
        client_company: review?.client_company ?? '',
        project: review?.project ?? '',
        email: review?.email ?? '',
        note: review?.note ?? '',
        ...(editing ? { action: 'edit', name: review.name ?? '', company: review.company ?? '', language: review.language ?? 'en' } : {}),
    });
    const close = () => !form.processing && onClose();
    const submit = (e) => {
        e.preventDefault();
        const opts = { preserveScroll: true, onSuccess: onClose };
        if (editing) form.patch(review.update, opts);
        else form.post(store, opts);
    };
    const text = (key) => ({ value: form.data[key], onChange: (e) => form.setData(key, e.target.value) });

    return (
        <Modal
            open
            onClose={close}
            onSubmit={submit}
            icon={editing ? Pencil : Plus}
            title={editing ? `Edit ${review.client_name}` : 'New review link'}
            description={editing ? null : 'Who it is for. The name and company fill in their review page; they can change them.'}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing || (editing && !form.isDirty)}>{form.processing ? 'Saving…' : editing ? 'Save' : 'Make the link'}</Button>
                </>
            }
        >
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="client_name" label="Client's name" error={form.errors.client_name}>
                    <Input id="client_name" data-autofocus required autoComplete="off" placeholder="Neema Joseph" {...text('client_name')} />
                </Field>
                <Field id="client_company" label="Company" hint="Optional" error={form.errors.client_company}>
                    <Input id="client_company" autoComplete="off" placeholder="Goldfinch Adventures" {...text('client_company')} />
                </Field>
            </div>
            <Field id="project" label="What you made for them" hint="Optional. Shown on their page: “…working with me on goldfinch-adventures.com”" error={form.errors.project}>
                <Input id="project" autoComplete="off" placeholder="goldfinch-adventures.com" {...text('project')} />
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="email" label="Their email" hint="Private. Only for the Email button" error={form.errors.email}>
                    <Input id="email" type="email" autoComplete="off" {...text('email')} />
                </Field>
                <Field id="note" label="Note for you" hint="Private" error={form.errors.note}>
                    <Input id="note" autoComplete="off" {...text('note')} />
                </Field>
            </div>
            {editing && review.text && (
                <div className="grid gap-4 rounded-lg bg-muted p-3 sm:grid-cols-2">
                    <Field id="name" label="Name on the review" error={form.errors.name}>
                        <Input id="name" autoComplete="off" {...text('name')} />
                    </Field>
                    <Field id="company" label="Company on the review" error={form.errors.company}>
                        <Input id="company" autoComplete="off" {...text('company')} />
                    </Field>
                    <div className="sm:col-span-2">
                        <Segmented name="language" label="Written in" value={form.data.language} onChange={(v) => form.setData('language', v)} options={[['en', 'English'], ['sw', 'Kiswahili']]} />
                    </div>
                </div>
            )}
        </Modal>
    );
}

function status(r) {
    if (r.status === 'submitted') return <Badge variant="medium">Waiting for you</Badge>;
    if (r.status === 'published') return <Badge variant="ok">Published {shortDate(r.published_at)}</Badge>;
    if (r.status === 'hidden') return <Badge variant="outline">Hidden</Badge>;
    if (r.status === 'opened') return <span className="text-xs text-muted-foreground">Opened {ago(r.opened_at)}, no review yet</span>;
    return <span className="text-xs text-muted-foreground">Link not opened yet · made {ago(r.created_at)}</span>;
}

function ReviewRow({ r, onShare, onEdit, onDelete }) {
    const [busy, setBusy] = useState(false);
    const act = (action) => router.patch(r.update, { action }, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => setBusy(false) });
    // what the review shows, where it differs from the link's name and company
    const shownAs = [r.name !== r.client_name && r.name, r.company && r.company !== r.client_company && r.company].filter(Boolean).join(', ') || null;

    return (
        <li className="grid gap-3 border-b border-hairline px-4 py-4 last:border-0 md:grid-cols-[minmax(0,1fr)_auto]">
            <div className="flex min-w-0 gap-3">
                <span className={`grid size-10 flex-none place-items-center rounded-full text-sm font-semibold ${fill(r.name || r.client_name)}`} aria-hidden>{r.initials}</span>
                <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <strong className="font-medium">{r.client_name}</strong>
                        {status(r)}
                    </div>
                    <div className="text-xs text-muted-foreground">
                        {[r.client_company, r.project].filter(Boolean).join(' · ')}
                        {shownAs && <> {r.client_company || r.project ? '·' : ''} shown as {shownAs}</>}
                        {r.note && <> · <span className="italic">{r.note}</span></>}
                    </div>
                    {r.text && (
                        <div className="mt-2 rounded-lg bg-muted px-3 py-2.5">
                            <div className="flex items-center gap-2"><Stars rating={r.rating} />{r.language === 'sw' && <span className="text-xs text-muted-foreground">Kiswahili</span>}<span className="text-xs text-muted-foreground">{ago(r.submitted_at)}</span></div>
                            <p className="mt-1.5 text-sm whitespace-pre-line" lang={r.language ?? 'en'}>{r.text}</p>
                        </div>
                    )}
                </div>
            </div>
            <div className="flex flex-wrap items-start gap-2 md:justify-end">
                {r.status === 'submitted' || r.status === 'hidden'
                    ? <Button size="sm" onClick={() => act('publish')} disabled={busy}><Send aria-hidden />Publish</Button>
                    : null}
                {r.status === 'submitted' || r.status === 'published'
                    ? <Button size="sm" variant="outline" onClick={() => act('hide')} disabled={busy}><EyeOff aria-hidden />Hide</Button>
                    : null}
                {['new', 'opened'].includes(r.status) && <Button size="sm" variant="outline" onClick={() => onShare(r)}><Link2 aria-hidden />Send link</Button>}
                <Button size="sm" variant="ghost" onClick={() => onEdit(r)} aria-label={`Edit ${r.client_name}`}><Pencil aria-hidden />Edit</Button>
                <Button size="sm" variant="ghost" className="text-flag-high" onClick={() => onDelete(r)} aria-label={`Delete the review link for ${r.client_name}`}><Trash2 aria-hidden /></Button>
            </div>
        </li>
    );
}

// Client reviews for pastatrade101.com: a link per client, their review,
// and Publish to put it on the portfolio's home page.
export default function Reviews({ reviews, counts, average, store, site, created }) {
    const [filter, setFilter] = useState(counts.submitted > 0 ? 'submitted' : 'all');
    const [adding, setAdding] = useState(false);
    const [editing, setEditing] = useState(null);
    const [sharing, setSharing] = useState(null);
    const [deleting, setDeleting] = useState(null);
    const [busy, setBusy] = useState(false);
    useEffect(() => {
        // A link was just made: offer to send it straight away.
        const made = created && reviews.find((r) => r.id === created);
        if (made) setSharing(made);
    }, [created]);
    const count = (f) => reviews.filter((r) => matches(r, f)).length;
    // the last one in a filter was just published or hidden: back to all
    useEffect(() => { if (filter !== 'all' && count(filter) === 0) setFilter('all'); }, [reviews]);
    const shown = useMemo(() => reviews.filter((r) => matches(r, filter)), [reviews, filter]);
    const published = counts.published ?? 0;

    return (
        <AdminLayout title="Reviews" active="reviews">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Portfolio</p>
                        <h1>Reviews</h1>
                    </div>
                    <div><Button onClick={() => setAdding(true)}><Plus aria-hidden />New review link</Button></div>
                </div>
                <p className="mt-2">
                    Each client gets their own link. Their review shows on <a href={site} target="_blank" rel="noreferrer" className="font-medium text-foreground">{site.replace(/^https?:\/\//, '')}</a> once you publish it.
                    {published > 0 && average != null && <> Now showing {published} {published === 1 ? 'review' : 'reviews'}, {average} average.</>}
                </p>
            </header>
            <div className="mb-3 flex flex-wrap gap-1.5" role="tablist" aria-label="Show">
                {FILTERS.map(([key, label]) => {
                    const n = count(key);
                    if (key !== 'all' && n === 0) return null;
                    return (
                        <button key={key} type="button" role="tab" aria-selected={filter === key} onClick={() => setFilter(key)}
                            className={`rounded-full px-3 py-1.5 text-sm ${filter === key ? 'bg-foreground font-medium text-background' : 'bg-card text-muted-foreground hover:text-foreground'}`}>
                            {label} <span className="tabular-nums opacity-70">{n}</span>
                        </button>
                    );
                })}
            </div>
            <Card>
                {shown.length > 0
                    ? <ul>{shown.map((r) => <ReviewRow key={r.id} r={r} onShare={setSharing} onEdit={setEditing} onDelete={setDeleting} />)}</ul>
                    : (
                        <div className="px-6 py-12 text-center">
                            <Star className="mx-auto text-muted-foreground" aria-hidden />
                            <p className="mt-3 font-medium">{reviews.length === 0 ? 'No review links yet' : 'Nothing here'}</p>
                            {reviews.length === 0 && <p className="mx-auto mt-1 max-w-md text-sm text-muted-foreground">Make a link for a happy client and send it on WhatsApp or by email. It takes them about a minute.</p>}
                        </div>
                    )}
            </Card>
            {adding && <LinkDialog store={store} onClose={() => setAdding(false)} />}
            {editing && <LinkDialog key={editing.id} review={editing} onClose={() => setEditing(null)} />}
            {sharing && <ShareDialog key={sharing.id} review={sharing} onClose={() => setSharing(null)} />}
            <ConfirmDialog
                open={deleting !== null}
                title={deleting ? `Delete the link for ${deleting.client_name}?` : ''}
                confirmLabel="Delete"
                busy={busy}
                onCancel={() => setDeleting(null)}
                onConfirm={() => router.delete(deleting.destroy, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); setDeleting(null); } })}
            >
                {deleting?.status === 'published' ? 'The review comes off pastatrade101.com and the link stops working.' : 'The link stops working'}{deleting?.text ? ' and their review is deleted.' : '.'} This cannot be undone.
            </ConfirmDialog>
        </AdminLayout>
    );
}
