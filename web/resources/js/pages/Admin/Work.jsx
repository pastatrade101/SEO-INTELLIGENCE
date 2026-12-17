import { Link, router, useForm } from '@inertiajs/react';
import { ArrowDown, ArrowLeft, ArrowUp, CircleAlert, Eye, EyeOff, ImagePlus, LoaderCircle, Pencil, Play, RotateCcw, Trash2, Upload, Check } from 'lucide-react';
import { useRef, useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import { Field } from '@/components/admin/FormBits';
import Modal from '@/components/admin/Modal';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Select } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { ago } from '@/lib/format';

const ACCEPT = 'image/jpeg,image/png,video/mp4';
const mb = (bytes) => (bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`);

// What WhatsApp will refuse, caught before the upload (the server checks again, and also the
// colours and video codecs a browser cannot read).
function precheck(file, settings) {
    const type = file.type || '';
    if (type === 'image/jpeg' || type === 'image/png') {
        return file.size > settings.max_image ? `Images can be at most 5 MB on WhatsApp, and this one is ${mb(file.size)}.` : null;
    }
    if (type === 'video/mp4') {
        return file.size > settings.max_video ? `Videos can be at most 16 MB on WhatsApp, and this one is ${mb(file.size)}.` : null;
    }
    if (type === 'video/quicktime') return 'WhatsApp cannot send MOV videos. Export it as an MP4 with H.264 video and AAC sound.';
    return settings.limits;
}

// One file per request (the server takes at most 24 MB in one), with progress.
function send(url, form, onProgress) {
    return new Promise((resolve) => {
        const xhr = new XMLHttpRequest();
        xhr.open('POST', url);
        xhr.setRequestHeader('Accept', 'application/json');
        xhr.setRequestHeader('X-Requested-With', 'XMLHttpRequest');
        const cookie = document.cookie.match(/(?:^|; )XSRF-TOKEN=([^;]+)/);
        if (cookie) xhr.setRequestHeader('X-XSRF-TOKEN', decodeURIComponent(cookie[1]));
        xhr.withCredentials = true;
        xhr.upload.onprogress = (e) => e.lengthComputable && onProgress(Math.round((e.loaded / e.total) * 100));
        xhr.onload = () => {
            let data = {};
            try { data = JSON.parse(xhr.responseText); } catch { data = {}; }
            if (xhr.status === 413) data = { message: 'The file is too big for the server. Videos can be at most 16 MB.' };
            resolve({ ok: xhr.status >= 200 && xhr.status < 300, status: xhr.status, data });
        };
        xhr.onerror = () => resolve({ ok: false, status: 0, data: { message: 'No connection. Check the network and try again.' } });
        xhr.send(form);
    });
}

const firstError = (r) => r.data?.errors ? Object.values(r.data.errors).flat()[0] : (r.data?.message || 'The upload failed. Try again.');

function UploadDialog({ groups, settings, store, onClose }) {
    const input = useRef(null);
    const [group, setGroup] = useState(groups[0].key);
    const [captionEn, setCaptionEn] = useState('');
    const [captionSw, setCaptionSw] = useState('');
    const [files, setFiles] = useState([]);
    const [running, setRunning] = useState(false);
    const finished = files.length > 0 && files.every((f) => ['done', 'refused'].includes(f.state));
    const ready = files.filter((f) => f.state === 'ready');

    const pick = (list) => setFiles((now) => [
        ...now.filter((f) => f.state !== 'done' && f.state !== 'refused'),
        ...[...list].map((file, n) => {
            const problem = precheck(file, settings);
            return { key: `${Date.now()}-${n}-${file.name}`, file, state: problem ? 'refused' : 'ready', note: problem, progress: 0 };
        }),
    ]);
    const update = (key, change) => setFiles((now) => now.map((f) => (f.key === key ? { ...f, ...change } : f)));

    const start = async (e) => {
        e.preventDefault();
        if (ready.length === 0 || running) return;
        setRunning(true);
        let added = 0;
        for (const f of ready) {
            update(f.key, { state: 'uploading', progress: 0 });
            const form = new FormData();
            form.append('file', f.file);
            form.append('group', group);
            if (captionEn.trim()) form.append('caption_en', captionEn.trim());
            if (captionSw.trim()) form.append('caption_sw', captionSw.trim());
            const r = await send(store, form, (p) => update(f.key, { progress: p }));
            if (r.ok) { added++; update(f.key, { state: 'done', note: null }); }
            else update(f.key, { state: 'refused', note: firstError(r) });
        }
        setRunning(false);
        if (added > 0) router.reload({ only: ['samples'], preserveScroll: true });
    };
    const close = () => !running && onClose();

    return (
        <Modal
            open
            wide
            onClose={close}
            onSubmit={start}
            icon={ImagePlus}
            title="Add work samples"
            description="Pick one file or several. They go to the end of their group, in the order you pick them."
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={running}>{finished ? 'Done' : 'Cancel'}</Button>
                    <Button type="submit" disabled={running || ready.length === 0}>
                        {running ? <><LoaderCircle className="animate-spin" aria-hidden />Uploading…</> : <><Upload aria-hidden />Upload {ready.length > 1 ? `${ready.length} files` : 'file'}</>}
                    </Button>
                </>
            }
        >
            <Field id="work-group" label="What kind of work" hint={groups.find((g) => g.key === group)?.note}>
                <Select id="work-group" value={group} onChange={(e) => setGroup(e.target.value)} disabled={running} className="w-full" data-autofocus>
                    {groups.map((g) => <option key={g.key} value={g.key}>{g.title}</option>)}
                </Select>
            </Field>
            <div className="grid gap-4 sm:grid-cols-2">
                <Field id="caption-en" label="Caption in English" hint="Optional. Shown under the photo.">
                    <Textarea id="caption-en" rows={2} maxLength={900} value={captionEn} onChange={(e) => setCaptionEn(e.target.value)} disabled={running} placeholder="Flyer for a restaurant opening" />
                </Field>
                <Field id="caption-sw" label="Caption in Kiswahili" hint="Optional. Without it, Kiswahili chats get the English one.">
                    <Textarea id="caption-sw" rows={2} maxLength={900} value={captionSw} onChange={(e) => setCaptionSw(e.target.value)} disabled={running} placeholder="Kipeperushi cha ufunguzi wa mgahawa" lang="sw" />
                </Field>
            </div>
            {files.length > 1 && (captionEn || captionSw) && <p className="-mt-2 text-xs text-muted-foreground">The caption goes on each of these files. You can change one later with Edit.</p>}
            <div>
                <input ref={input} type="file" accept={ACCEPT} multiple className="sr-only" id="work-files" onChange={(e) => { pick(e.target.files); e.target.value = ''; }} disabled={running} />
                <label htmlFor="work-files" className="flex cursor-pointer flex-col items-center gap-1 rounded-xl border border-dashed border-border bg-muted/40 px-4 py-6 text-center hover:bg-muted has-[:focus-visible]:outline-2">
                    <ImagePlus size={22} className="text-muted-foreground" aria-hidden />
                    <span className="text-sm font-medium">Choose files</span>
                    <span className="text-xs text-muted-foreground">{settings.limits}</span>
                </label>
            </div>
            {files.length > 0 && (
                <ul className="divide-y divide-hairline rounded-lg border border-border">
                    {files.map((f) => (
                        <li key={f.key} className="flex items-start gap-3 px-3 py-2.5 text-sm">
                            <span className="mt-0.5 shrink-0">
                                {f.state === 'done' && <Check size={16} className="text-flag-ok" aria-label="Added" />}
                                {f.state === 'refused' && <CircleAlert size={16} className="text-flag-high" aria-label="Not added" />}
                                {f.state === 'uploading' && <LoaderCircle size={16} className="animate-spin text-muted-foreground" aria-label="Uploading" />}
                                {f.state === 'ready' && <Upload size={16} className="text-muted-foreground" aria-label="Waiting" />}
                            </span>
                            <span className="min-w-0 flex-1">
                                <span className="flex items-baseline gap-2"><span className="truncate font-medium">{f.file.name}</span><span className="shrink-0 text-xs text-muted-foreground tabular-nums">{mb(f.file.size)}</span></span>
                                {f.state === 'uploading' && (
                                    <span className="mt-1.5 block h-1.5 rounded-full bg-muted" role="progressbar" aria-valuenow={f.progress} aria-valuemin={0} aria-valuemax={100} aria-label={`Uploading ${f.file.name}`}>
                                        <span className="block h-1.5 rounded-full bg-primary transition-[width]" style={{ width: `${f.progress}%` }} />
                                    </span>
                                )}
                                {f.note && <span className="mt-0.5 block text-xs text-flag-high">{f.note}</span>}
                                {f.state === 'done' && <span className="mt-0.5 block text-xs text-muted-foreground">Added</span>}
                            </span>
                            {f.state === 'ready' && !running && (
                                <button type="button" className="shrink-0 text-xs text-muted-foreground hover:text-foreground" onClick={() => setFiles((now) => now.filter((x) => x.key !== f.key))}>Remove</button>
                            )}
                        </li>
                    ))}
                </ul>
            )}
        </Modal>
    );
}

function EditDialog({ sample, groups, onClose }) {
    const form = useForm({ action: 'edit', group: sample.group, caption_en: sample.caption_en ?? '', caption_sw: sample.caption_sw ?? '' });
    const close = () => !form.processing && onClose();
    const submit = (e) => { e.preventDefault(); form.patch(sample.update, { preserveScroll: true, onSuccess: onClose }); };

    return (
        <Modal
            open
            onClose={close}
            onSubmit={submit}
            icon={Pencil}
            title={`Edit ${sample.name}`}
            footer={
                <>
                    <Button type="button" variant="outline" onClick={close} disabled={form.processing}>Cancel</Button>
                    <Button type="submit" disabled={form.processing || !form.isDirty}>{form.processing ? 'Saving…' : 'Save'}</Button>
                </>
            }
        >
            <Field id="edit-group" label="What kind of work" error={form.errors.group}>
                <Select id="edit-group" value={form.data.group} onChange={(e) => form.setData('group', e.target.value)} className="w-full" data-autofocus>
                    {groups.map((g) => <option key={g.key} value={g.key}>{g.title}</option>)}
                </Select>
            </Field>
            <Field id="edit-en" label="Caption in English" hint="Optional" error={form.errors.caption_en}>
                <Textarea id="edit-en" rows={2} maxLength={900} value={form.data.caption_en} onChange={(e) => form.setData('caption_en', e.target.value)} />
            </Field>
            <Field id="edit-sw" label="Caption in Kiswahili" hint="Optional. Without it, Kiswahili chats get the English one." error={form.errors.caption_sw}>
                <Textarea id="edit-sw" rows={2} maxLength={900} value={form.data.caption_sw} onChange={(e) => form.setData('caption_sw', e.target.value)} lang="sw" />
            </Field>
        </Modal>
    );
}

function Thumb({ s }) {
    return (
        <a href={s.preview} target="_blank" rel="noreferrer" className="relative block aspect-square overflow-hidden rounded-lg bg-muted" aria-label={`Open ${s.name}`}>
            {s.kind === 'image'
                ? <img src={s.thumb || s.preview} alt="" loading="lazy" className={`size-full object-cover ${s.visible ? '' : 'opacity-50'}`} />
                : <video src={`${s.preview}#t=0.1`} preload="metadata" muted playsInline className={`size-full object-cover ${s.visible ? '' : 'opacity-50'}`} />}
            {s.kind === 'video' && <span className="absolute bottom-2 left-2 grid size-8 place-items-center rounded-full bg-black/60 text-white"><Play size={14} aria-hidden fill="currentColor" /></span>}
        </a>
    );
}

function SampleCard({ s, n, count, videos, onEdit, onDelete }) {
    const [busy, setBusy] = useState(false);
    const act = (action) => router.patch(s.update, { action }, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => setBusy(false) });
    const caption = s.caption_en || s.caption_sw;

    return (
        <li className="flex min-w-0 flex-col gap-2">
            <Thumb s={s} />
            <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                    <span className="text-xs font-semibold text-muted-foreground tabular-nums">{n + 1}</span>
                    <span className="truncate text-sm font-medium" title={s.name}>{s.name}</span>
                </div>
                <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                    <span className="tabular-nums">{s.size}</span>
                    {s.kind === 'video' && <Badge variant={videos ? 'info' : 'outline'}>{videos ? 'Video' : 'Video, not sent yet'}</Badge>}
                    {!s.visible && <Badge variant="outline">Hidden</Badge>}
                </div>
                {caption && <p className="mt-1 line-clamp-2 text-xs text-muted-foreground">{caption}</p>}
                {s.last_error && (
                    <div className="mt-2 rounded-md bg-flag-high-bg px-2.5 py-2 text-xs text-flag-high">
                        <p><strong>WhatsApp could not send this</strong> ({ago(s.last_failed_at)}), so the assistant skips it. Re-export the file and add it again.</p>
                        <p className="mt-1 opacity-80">{s.last_error}</p>
                        <button type="button" onClick={() => act('retry')} disabled={busy} className="mt-1.5 inline-flex items-center gap-1 font-medium underline-offset-2 hover:underline"><RotateCcw size={12} aria-hidden />Try it again</button>
                    </div>
                )}
            </div>
            <div className="mt-auto flex flex-wrap items-center gap-1">
                <Button size="icon" variant="ghost" onClick={() => act('up')} disabled={busy || n === 0} aria-label={`Move ${s.name} earlier`} title="Earlier"><ArrowUp aria-hidden /></Button>
                <Button size="icon" variant="ghost" onClick={() => act('down')} disabled={busy || n === count - 1} aria-label={`Move ${s.name} later`} title="Later"><ArrowDown aria-hidden /></Button>
                <Button size="icon" variant="ghost" onClick={() => act(s.visible ? 'hide' : 'show')} disabled={busy} aria-label={s.visible ? `Hide ${s.name}` : `Show ${s.name}`} title={s.visible ? 'Hide' : 'Show'}>
                    {s.visible ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                </Button>
                <Button size="icon" variant="ghost" onClick={() => onEdit(s)} aria-label={`Edit ${s.name}`} title="Edit"><Pencil aria-hidden /></Button>
                <Button size="icon" variant="ghost" className="text-flag-high" onClick={() => onDelete(s)} aria-label={`Delete ${s.name}`} title="Delete"><Trash2 aria-hidden /></Button>
            </div>
        </li>
    );
}

// "Our work": the photos (and later videos) the WhatsApp assistant sends to a
// customer who picks a kind of design or asks to see examples.
export default function Work({ groups, samples, settings, routes }) {
    const [adding, setAdding] = useState(false);
    const [editing, setEditing] = useState(null);
    const [deleting, setDeleting] = useState(null);
    const [busy, setBusy] = useState(false);

    return (
        <AdminLayout title="Our work" active="work">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker"><Link href={routes.assistant} className="inline-flex items-center gap-1 hover:text-foreground"><ArrowLeft size={13} aria-hidden />WhatsApp assistant</Link></p>
                        <h1>Our work</h1>
                    </div>
                    <div><Button onClick={() => setAdding(true)}><ImagePlus aria-hidden />Add work</Button></div>
                </div>
                <p className="mt-2">
                    When a customer picks a kind of design, the assistant sends the first {settings.per_pick} shown here as photos, in this order, then asks its next question. Asking to see examples gets a few too. Each chat gets them once.
                </p>
                <p className="mt-2 text-sm"><strong className="font-medium text-foreground">Each photo sent uses one WhatsApp message</strong> from your Makutano Connect credits, like any reply.{!settings.videos && ' Videos are kept here and go out once Connect can send video messages.'}</p>
            </header>

            <div className="space-y-4">
                {groups.map((g) => {
                    const list = samples.filter((s) => s.group === g.key);
                    return (
                        <Card key={g.key} className="p-4 sm:p-5">
                            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
                                <h2 className="text-base font-semibold">{g.title} <span className="font-normal text-muted-foreground tabular-nums">{list.length}</span></h2>
                                <p className="text-xs text-muted-foreground">{g.note}</p>
                            </div>
                            {list.length > 0
                                ? (
                                    <ul className="mt-4 grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-5">
                                        {list.map((s, n) => <SampleCard key={s.id} s={s} n={n} count={list.length} videos={settings.videos} onEdit={setEditing} onDelete={setDeleting} />)}
                                    </ul>
                                )
                                : <p className="mt-3 text-sm text-muted-foreground">None yet. A customer who picks this gets the next question straight away.</p>}
                        </Card>
                    );
                })}
            </div>

            {adding && <UploadDialog groups={groups} settings={settings} store={routes.store} onClose={() => setAdding(false)} />}
            {editing && <EditDialog key={editing.id} sample={editing} groups={groups} onClose={() => setEditing(null)} />}
            <ConfirmDialog
                open={deleting !== null}
                title={deleting ? `Delete ${deleting.name}?` : ''}
                confirmLabel="Delete"
                busy={busy}
                onCancel={() => setDeleting(null)}
                onConfirm={() => router.delete(deleting.destroy, { preserveScroll: true, onStart: () => setBusy(true), onFinish: () => { setBusy(false); setDeleting(null); } })}
            >
                The file is deleted and the assistant stops sending it. Customers who already got it keep their copy.
            </ConfirmDialog>
        </AdminLayout>
    );
}
