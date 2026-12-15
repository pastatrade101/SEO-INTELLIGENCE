import { router } from '@inertiajs/react';
import { CheckCircle2, CircleAlert, FileText, LoaderCircle, Paperclip, PenLine, RotateCcw, Send, Trash2, Undo2, X } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import Modal from '@/components/admin/Modal';
import { bytes, fullWhen, person, when } from '@/components/admin/MailBits';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { cn } from '@/lib/utils';

// Writing, replying and forwarding in Admin → Mail (mail module step 2).
// The composer talks JSON to MailSendController; a message first waits the
// "Undo send" seconds, and only the outbox saying "sent" means it went.

export async function api(method, url, body) {
    const headers = { Accept: 'application/json', 'X-Requested-With': 'XMLHttpRequest' };
    const cookie = document.cookie.match(/(?:^|; )XSRF-TOKEN=([^;]+)/);
    if (cookie) headers['X-XSRF-TOKEN'] = decodeURIComponent(cookie[1]);
    else {
        const meta = document.querySelector('meta[name="csrf-token"]')?.content;
        if (meta) headers['X-CSRF-TOKEN'] = meta;
    }
    let payload;
    if (body instanceof FormData) payload = body;
    else if (body !== undefined) {
        headers['Content-Type'] = 'application/json';
        payload = JSON.stringify(body);
    }
    try {
        const res = await fetch(url, { method, headers, body: payload, credentials: 'same-origin' });
        let data = {};
        try { data = await res.json(); } catch { data = {}; }
        return { ok: res.ok, status: res.status, data };
    } catch {
        return { ok: false, status: 0, data: { message: 'No connection. Check the network and try again.' } };
    }
}

export function problem(r) {
    const errors = r.data?.errors;
    if (errors && typeof errors === 'object') {
        const first = Object.values(errors)[0];
        if (Array.isArray(first) && first[0]) return first[0];
    }
    return r.data?.message || 'Something went wrong. Try again.';
}

const uuid = () => (window.crypto?.randomUUID ? window.crypto.randomUUID() : `${Date.now()}-${Math.random().toString(16).slice(2)}-${Math.random().toString(16).slice(2)}`);
const EMAIL = /^[^\s@<>(),;:"]+@[^\s@<>(),;:"]+\.[^\s@<>(),;:"]+$/;
const sigBlock = (sig) => (sig ? `-- \n${sig}` : '');
const quoteLines = (text) => (text || '').replace(/\s+$/, '').split('\n').map((l) => (l.startsWith('>') ? `>${l}` : `> ${l}`)).join('\n');
const baseSubject = (s) => (s || '').replace(/^\s*((re|fwd?|aw|sv|antw)\s*:\s*)+/i, '').trim();

function senderFor(compose, accountId) {
    return compose.senders.find((s) => s.id === accountId) ?? compose.senders.find((s) => s.is_default) ?? compose.senders[0] ?? null;
}

function blank(compose, accountId) {
    const from = senderFor(compose, accountId);
    return {
        key: uuid(), draftId: null, accountId: from?.id ?? '', mode: 'new', replyToMessageId: null,
        to: [], cc: [], bcc: [], subject: '', body: from?.signature_text ? `\n\n${sigBlock(from.signature_text)}` : '',
        uploads: [], forwards: [], showCc: false, showBcc: false, title: 'New message',
    };
}

export function newMessage(compose, accountId) {
    return blank(compose, accountId);
}

// Reply or reply all to one message of a conversation.
export function replyTo(compose, thread, m, mode) {
    const s = blank(compose, thread.account_id);
    const own = new Set(compose.own);
    const toList = m.outbound ? m.to : (m.reply_to.length ? m.reply_to : [{ name: m.from_name || '', address: m.from_address }]);
    const to = dedupe(toList.filter((a) => a.address && (m.outbound || !own.has(a.address.toLowerCase()))));
    const taken = new Set(to.map((a) => a.address.toLowerCase()));
    const cc = mode === 'reply_all'
        ? dedupe([...(m.outbound ? [] : m.to), ...m.cc].filter((a) => a.address && !own.has(a.address.toLowerCase()) && !taken.has(a.address.toLowerCase())))
        : [];
    const from = senderFor(compose, thread.account_id);
    const who = m.from_name ? `${m.from_name} <${m.from_address}>` : m.from_address;
    const subject = /^\s*re\s*:/i.test(m.subject || thread.subject) ? (m.subject || thread.subject) : `Re: ${baseSubject(m.subject || thread.subject)}`;
    return {
        ...s, mode, replyToMessageId: m.id, to, cc, showCc: cc.length > 0, subject,
        body: `\n\n${from?.signature_text ? `${sigBlock(from.signature_text)}\n\n` : ''}On ${fullWhen(m.received_at)}, ${who} wrote:\n${quoteLines(m.body_text)}\n`,
        title: mode === 'reply_all' ? 'Reply all' : 'Reply',
    };
}

export function forwardOf(compose, thread, m) {
    const s = blank(compose, thread.account_id);
    const from = senderFor(compose, thread.account_id);
    const head = [
        '---------- Forwarded message ---------',
        `From: ${m.from_name ? `${m.from_name} <${m.from_address}>` : m.from_address}`,
        `Date: ${fullWhen(m.received_at)}`,
        `Subject: ${m.subject}`,
        `To: ${m.to.map(person).join(', ')}`,
        ...(m.cc.length ? [`Cc: ${m.cc.map(person).join(', ')}`] : []),
    ].join('\n');
    return {
        ...s, mode: 'forward', replyToMessageId: m.id, subject: `Fwd: ${baseSubject(m.subject || thread.subject)}`,
        body: `\n\n${from?.signature_text ? `${sigBlock(from.signature_text)}\n\n` : ''}${head}\n\n${(m.body_text || '').replace(/\s+$/, '')}\n`,
        forwards: m.attachments.filter((a) => !a.inline).map((a) => ({ id: a.id, filename: a.filename, size_bytes: a.size_bytes })),
        title: 'Forward',
    };
}

// A saved draft (or a message taken back with Undo) opened again.
export function fromItem(compose, item, attachments = []) {
    const names = Object.fromEntries(attachments.map((a) => [a.id, a]));
    return {
        key: uuid(), draftId: item.id, accountId: senderFor(compose, item.account_id)?.id ?? '', mode: item.mode, replyToMessageId: item.reply_to_message_id,
        to: item.to_list, cc: item.cc_list, bcc: item.bcc_list, subject: item.subject, body: item.body_text,
        uploads: item.uploads, forwards: item.forward_attachment_ids.map((id) => ({ id, filename: names[id]?.filename ?? 'Forwarded file', size_bytes: names[id]?.size_bytes ?? 0 })),
        showCc: item.cc_list.length > 0, showBcc: item.bcc_list.length > 0, title: 'Draft',
    };
}

function dedupe(list) {
    const seen = new Set();
    return list.filter((a) => {
        const k = a.address.toLowerCase();
        if (seen.has(k)) return false;
        seen.add(k);
        return true;
    }).map((a) => ({ name: a.name || '', address: a.address.toLowerCase() }));
}

function parseAddresses(text) {
    const out = [];
    const rest = [];
    for (const part of text.split(/[,;\n]+/)) {
        const p = part.trim();
        if (!p) continue;
        const m = p.match(/^(.*?)<([^>]+)>$/);
        const name = m ? m[1].trim().replace(/^"|"$/g, '') : '';
        const address = (m ? m[2] : p).trim().toLowerCase();
        if (EMAIL.test(address)) out.push({ name, address });
        else rest.push(p);
    }
    return [out, rest.join(', ')];
}

function AddressField({ id, label, value, onChange, contactsUrl, autoFocus }) {
    const [text, setText] = useState('');
    const [hints, setHints] = useState([]);
    const [active, setActive] = useState(0);
    const [bad, setBad] = useState(false);
    const inputRef = useRef(null);

    useEffect(() => {
        const q = text.trim();
        if (q.length < 2) { setHints([]); return undefined; }
        const t = setTimeout(async () => {
            const r = await api('GET', `${contactsUrl}?q=${encodeURIComponent(q)}`);
            const taken = new Set(value.map((a) => a.address));
            setHints(r.ok ? (r.data.contacts ?? []).filter((c) => !taken.has(c.address)).slice(0, 6) : []);
            setActive(0);
        }, 180);
        return () => clearTimeout(t);
    }, [text, contactsUrl, value]);

    const add = (list) => onChange(dedupe([...value, ...list]));
    const commit = () => {
        const [found, rest] = parseAddresses(text);
        if (found.length) add(found);
        setText(rest);
        setBad(rest.trim() !== '');
        setHints([]);
    };

    return (
        <div className="flex items-start gap-2 border-b border-hairline py-1.5">
            <label htmlFor={id} className="w-10 shrink-0 pt-1.5 text-sm text-muted-foreground">{label}</label>
            <div className="relative min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1" onClick={() => inputRef.current?.focus()}>
                    {value.map((a) => (
                        <span key={a.address} className="inline-flex max-w-full items-center gap-1 rounded-full bg-muted py-0.5 pr-1 pl-2.5 text-[13px]" title={a.address}>
                            <span className="truncate">{a.name || a.address}</span>
                            <button type="button" className="grid size-5 place-items-center rounded-full text-muted-foreground hover:bg-background hover:text-foreground" aria-label={`Remove ${a.address}`}
                                onClick={(e) => { e.stopPropagation(); onChange(value.filter((x) => x.address !== a.address)); inputRef.current?.focus(); }}>
                                <X size={12} aria-hidden />
                            </button>
                        </span>
                    ))}
                    <input
                        id={id}
                        ref={inputRef}
                        data-autofocus={autoFocus ? true : undefined}
                        value={text}
                        autoComplete="off"
                        className={cn('h-8 min-w-40 flex-1 bg-transparent text-sm outline-none', bad && 'text-flag-high')}
                        onChange={(e) => { setText(e.target.value); setBad(false); }}
                        onPaste={(e) => {
                            const t = e.clipboardData.getData('text');
                            if (/[,;\n]/.test(t)) { e.preventDefault(); const [found, rest] = parseAddresses(t); add(found); setText(rest); }
                        }}
                        onKeyDown={(e) => {
                            if (hints.length && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
                                e.preventDefault();
                                setActive((i) => (i + (e.key === 'ArrowDown' ? 1 : hints.length - 1)) % hints.length);
                            } else if ((e.key === 'Enter' || e.key === 'Tab') && hints.length && text.trim()) {
                                e.preventDefault();
                                add([hints[active]]); setText(''); setHints([]);
                            } else if (e.key === 'Enter' || e.key === ',' || e.key === ';') {
                                if (text.trim()) { e.preventDefault(); commit(); } else if (e.key === 'Enter') e.preventDefault();
                            } else if (e.key === 'Backspace' && text === '' && value.length) {
                                onChange(value.slice(0, -1));
                            } else if (e.key === 'Escape' && hints.length) {
                                e.stopPropagation(); e.preventDefault(); setHints([]);
                            }
                        }}
                        onBlur={() => setTimeout(() => { if (inputRef.current && document.activeElement !== inputRef.current) commit(); }, 150)}
                    />
                </div>
                {bad && <p className="text-xs text-flag-high">That is not an email address.</p>}
                {hints.length > 0 && (
                    <ul role="listbox" className="absolute top-full left-0 z-10 mt-1 w-full max-w-sm overflow-hidden rounded-lg bg-card py-1 shadow-lg ring-1 ring-black/10">
                        {hints.map((c, i) => (
                            <li key={c.address} role="option" aria-selected={i === active}>
                                <button type="button" onMouseDown={(e) => { e.preventDefault(); add([c]); setText(''); setHints([]); inputRef.current?.focus(); }}
                                    className={cn('block w-full px-3 py-1.5 text-left text-sm', i === active ? 'bg-accent' : 'hover:bg-muted')}>
                                    <span className="font-medium">{c.name || c.address}</span>{c.name && <span className="ml-1.5 text-muted-foreground">{c.address}</span>}
                                </button>
                            </li>
                        ))}
                    </ul>
                )}
            </div>
        </div>
    );
}

// The popup. `start` is the message as it opens (newMessage, replyTo, forwardOf, fromItem).
export function Composer({ start, compose, routes, onClose, onSent }) {
    const [s, setS] = useState(start);
    const [files, setFiles] = useState([]);
    const [error, setError] = useState(null);
    const [busy, setBusy] = useState(null);
    const [saved, setSaved] = useState(null);
    const dirty = useRef(false);
    const draftId = useRef(start.draftId);
    const fileRef = useRef(null);
    const bodyRef = useRef(null);
    const from = senderFor(compose, s.accountId);

    const set = (patch) => { dirty.current = true; setSaved(null); setS((x) => ({ ...x, ...patch })); };
    const hasContent = s.to.length + s.cc.length + s.bcc.length > 0 || s.subject.trim() !== '' || s.uploads.length > 0
        || s.body.replace(from?.signature_text ? sigBlock(from.signature_text) : '', '').trim() !== '';
    const uploading = files.some((f) => f.state === 'uploading');
    const totalBytes = [...s.uploads, ...s.forwards].reduce((n, f) => n + (f.size_bytes || 0), 0);

    const payload = useCallback((x) => ({
        account_id: x.accountId, idempotency_key: x.key, mode: x.mode, reply_to_message_id: x.replyToMessageId,
        to: x.to, cc: x.cc, bcc: x.bcc, subject: x.subject, body_text: x.body,
        upload_ids: x.uploads.map((u) => u.id), forward_attachment_ids: x.forwards.map((f) => f.id), draft_id: draftId.current,
    }), []);

    const saveDraft = useCallback(async (x) => {
        const r = await api('POST', routes.drafts, payload(x));
        if (r.ok) {
            draftId.current = r.data.id;
            dirty.current = false;
            setSaved(new Date());
        }
        return r;
    }, [payload, routes.drafts]);

    // Saved as you write, like webmail: a few seconds after the last change.
    useEffect(() => {
        if (!dirty.current || !hasContent || busy) return undefined;
        const t = setTimeout(() => { if (dirty.current) saveDraft(s); }, 4000);
        return () => clearTimeout(t);
    }, [s, hasContent, busy, saveDraft]);

    // A reply starts in the message, above the quote, like Gmail; a new message
    // or a forward starts in To (Modal focuses [data-autofocus]).
    useEffect(() => {
        const el = bodyRef.current;
        const replying = start.mode === 'reply' || start.mode === 'reply_all';
        if (el && replying && start.to.length + start.cc.length > 0) {
            const t = setTimeout(() => { el.focus(); el.setSelectionRange(0, 0); el.scrollTop = 0; }, 0);
            return () => clearTimeout(t);
        }
        if (!replying || start.to.length === 0) {
            const t = setTimeout(() => document.getElementById('compose-to')?.focus(), 0);
            return () => clearTimeout(t);
        }
        return undefined;
    }, [start]);

    const close = async () => {
        if (busy) return;
        if (dirty.current && hasContent) {
            setBusy('saving');
            const r = await saveDraft(s);
            setBusy(null);
            if (!r.ok) { setError(`Not saved: ${problem(r)}`); return; }
            onClose('saved');
            return;
        }
        onClose(draftId.current && hasContent ? 'saved' : null);
    };

    const discard = async () => {
        if (busy) return;
        if (draftId.current) {
            setBusy('discarding');
            await api('DELETE', routes.draft.replace('__ID__', draftId.current));
            setBusy(null);
        }
        onClose('discarded');
    };

    const changeFrom = (id) => {
        const next = senderFor(compose, id);
        let body = s.body;
        const oldSig = from?.signature_text ?? '';
        const newSig = next?.signature_text ?? '';
        if (oldSig && body.includes(sigBlock(oldSig))) body = body.replace(sigBlock(oldSig), newSig ? sigBlock(newSig) : '');
        else if (!oldSig && newSig) {
            const at = body.search(/\n(On .+ wrote:|---------- Forwarded message)/);
            body = at >= 0 ? `${body.slice(0, at)}\n${sigBlock(newSig)}\n${body.slice(at)}` : `${body.replace(/\s+$/, '')}\n\n${sigBlock(newSig)}`;
        }
        set({ accountId: id, body });
    };

    const attach = async (list) => {
        setError(null);
        for (const file of list) {
            const ext = (file.name.split('.').pop() || '').toLowerCase();
            const tmp = uuid();
            if (compose.blocked.includes(ext)) { setFiles((f) => [...f, { tmp, name: file.name, state: 'error', note: `Programs and scripts (.${ext}) cannot be sent.` }]); continue; }
            if (file.size > compose.max_file) { setFiles((f) => [...f, { tmp, name: file.name, state: 'error', note: `Over ${bytes(compose.max_file)}.` }]); continue; }
            setFiles((f) => [...f, { tmp, name: file.name, size: file.size, state: 'uploading' }]);
            const form = new FormData();
            form.append('file', file);
            const r = await api('POST', routes.uploads, form);
            if (r.ok) {
                setFiles((f) => f.filter((x) => x.tmp !== tmp));
                dirty.current = true;
                setS((x) => ({ ...x, uploads: [...x.uploads, r.data] }));
            } else {
                setFiles((f) => f.map((x) => (x.tmp === tmp ? { ...x, state: 'error', note: problem(r) } : x)));
            }
        }
    };

    const send = async () => {
        setError(null);
        if (s.to.length + s.cc.length + s.bcc.length === 0) { setError('Add at least one recipient.'); return; }
        if (totalBytes > compose.max_total) { setError(`The attachments come to more than ${bytes(compose.max_total)}.`); return; }
        if (!s.subject.trim() && !window.confirm('Send this message without a subject?')) return;
        setBusy('sending');
        const r = await api('POST', routes.send, payload(s));
        setBusy(null);
        if (!r.ok) { setError(problem(r)); return; }
        dirty.current = false;
        onSent(r.data.item);
    };

    return (
        <Modal
            open
            wide
            onClose={close}
            icon={PenLine}
            title={s.title}
            onSubmit={(e) => { e.preventDefault(); send(); }}
            footer={(
                <>
                    <label className="mr-auto">
                        <input ref={fileRef} type="file" multiple className="sr-only" onChange={(e) => { attach([...e.target.files]); e.target.value = ''; }} />
                        <Button type="button" variant="outline" onClick={() => fileRef.current?.click()} disabled={!!busy}><Paperclip aria-hidden />Attach</Button>
                    </label>
                    <span className="hidden text-xs text-muted-foreground sm:inline" aria-live="polite">
                        {busy === 'saving' ? 'Saving…' : saved ? `Draft saved ${saved.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}` : ''}
                    </span>
                    <Button type="button" variant="ghost" onClick={discard} disabled={!!busy} title="Discard this message"><Trash2 aria-hidden />Discard</Button>
                    <Button type="submit" disabled={!!busy || uploading || !compose.senders.length}>
                        {busy === 'sending' ? <><LoaderCircle className="animate-spin" aria-hidden />Sending…</> : <><Send aria-hidden />Send</>}
                    </Button>
                </>
            )}
        >
            <div className="-mt-2 grid">
                <div className="flex items-center gap-2 border-b border-hairline py-1.5">
                    <label htmlFor="compose-from" className="w-10 shrink-0 text-sm text-muted-foreground">From</label>
                    {compose.senders.length > 1 ? (
                        <Select id="compose-from" className="h-8 w-auto border-0 bg-transparent px-1 text-sm" value={s.accountId} onChange={(e) => changeFrom(e.target.value)}>
                            {compose.senders.map((a) => <option key={a.id} value={a.id}>{a.display_name} &lt;{a.email_address}&gt;</option>)}
                        </Select>
                    ) : <span id="compose-from" className="text-sm">{from ? `${from.display_name} <${from.email_address}>` : 'No mailbox can send yet'}</span>}
                </div>
                <div className="relative">
                    <AddressField id="compose-to" label="To" value={s.to} onChange={(to) => set({ to })} contactsUrl={routes.contacts} autoFocus={s.mode === 'new' || s.mode === 'forward'} />
                    {(!s.showCc || !s.showBcc) && (
                        <div className="absolute top-2 right-0 flex gap-1 text-xs">
                            {!s.showCc && <button type="button" className="rounded px-1.5 py-0.5 text-muted-foreground hover:bg-muted hover:text-foreground" onClick={() => setS((x) => ({ ...x, showCc: true }))}>Cc</button>}
                            {!s.showBcc && <button type="button" className="rounded px-1.5 py-0.5 text-muted-foreground hover:bg-muted hover:text-foreground" onClick={() => setS((x) => ({ ...x, showBcc: true }))}>Bcc</button>}
                        </div>
                    )}
                </div>
                {s.showCc && <AddressField id="compose-cc" label="Cc" value={s.cc} onChange={(cc) => set({ cc })} contactsUrl={routes.contacts} />}
                {s.showBcc && <AddressField id="compose-bcc" label="Bcc" value={s.bcc} onChange={(bcc) => set({ bcc })} contactsUrl={routes.contacts} />}
                <div className="border-b border-hairline py-1">
                    <Input aria-label="Subject" placeholder="Subject" className="h-9 border-0 bg-transparent px-0 text-[15px] font-medium shadow-none focus-visible:outline-0" value={s.subject} onChange={(e) => set({ subject: e.target.value })} />
                </div>
                <Textarea ref={bodyRef} aria-label="Message" className="mt-3 min-h-[300px] resize-y border-0 bg-transparent px-0 text-[14px] leading-relaxed focus-visible:outline-0"
                    value={s.body} onChange={(e) => set({ body: e.target.value })} />

                {(s.uploads.length > 0 || s.forwards.length > 0 || files.length > 0) && (
                    <ul className="mt-3 flex flex-wrap gap-2">
                        {[...s.forwards.map((f) => ({ ...f, kind: 'forward' })), ...s.uploads.map((f) => ({ ...f, kind: 'upload' }))].map((f) => (
                            <li key={`${f.kind}-${f.id}`} className="inline-flex max-w-full items-center gap-2 rounded-lg bg-muted px-2.5 py-1.5 text-[13px]">
                                <FileText size={14} className="shrink-0 text-muted-foreground" aria-hidden />
                                <span className="truncate">{f.filename}</span>
                                {f.size_bytes > 0 && <span className="shrink-0 text-xs text-muted-foreground">{bytes(f.size_bytes)}</span>}
                                <button type="button" aria-label={`Remove ${f.filename}`} className="grid size-5 place-items-center rounded-full text-muted-foreground hover:bg-background hover:text-foreground"
                                    onClick={() => set(f.kind === 'forward' ? { forwards: s.forwards.filter((x) => x.id !== f.id) } : { uploads: s.uploads.filter((x) => x.id !== f.id) })}>
                                    <X size={12} aria-hidden />
                                </button>
                            </li>
                        ))}
                        {files.map((f) => (
                            <li key={f.tmp} className={cn('inline-flex max-w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-[13px]', f.state === 'error' ? 'bg-flag-high-bg text-flag-high' : 'bg-muted')}>
                                {f.state === 'uploading' ? <LoaderCircle size={14} className="shrink-0 animate-spin" aria-hidden /> : <CircleAlert size={14} className="shrink-0" aria-hidden />}
                                <span className="truncate">{f.name}</span>
                                {f.note && <span className="text-xs">{f.note}</span>}
                                {f.state === 'error' && <button type="button" aria-label="Dismiss" className="grid size-5 place-items-center rounded-full hover:bg-background" onClick={() => setFiles((x) => x.filter((y) => y.tmp !== f.tmp))}><X size={12} aria-hidden /></button>}
                            </li>
                        ))}
                    </ul>
                )}
                {totalBytes > 0 && <p className="mt-2 text-xs text-muted-foreground">{bytes(totalBytes)} of {bytes(compose.max_total)} attached</p>}
                {!compose.sending_on && <p className="mt-3 rounded-lg bg-muted px-3 py-2 text-sm">Sending is turned off on this server (MAILBOX_SEND=off): messages wait in the outbox.</p>}
                {error && <p role="alert" className="mt-3 flex gap-2 rounded-lg bg-flag-high-bg px-3 py-2 text-sm text-flag-high"><CircleAlert size={16} className="mt-0.5 shrink-0" aria-hidden />{error}</p>}
            </div>
        </Modal>
    );
}

// After Send: "Sending in 9… Undo", then what the outbox says.
export function SendToast({ item, routes, onUndo, onDone }) {
    const [state, setState] = useState(item);
    const [now, setNow] = useState(Date.now());
    const [busy, setBusy] = useState(false);
    const [note, setNote] = useState(null);
    const sendAt = state.send_after ? new Date(state.send_after).getTime() : 0;
    const waiting = state.status === 'queued' && state.attempts === 0 && sendAt > now;
    const finished = state.status === 'sent' || state.status === 'cancelled';

    useEffect(() => {
        const tick = setInterval(() => setNow(Date.now()), 250);
        return () => clearInterval(tick);
    }, []);

    useEffect(() => {
        if (finished || state.status === 'failed' || state.status === 'draft') return undefined;
        const t = setInterval(async () => {
            const r = await api('GET', routes.outbox);
            const fresh = r.ok ? (r.data.items ?? []).find((x) => x.id === state.id) : null;
            if (fresh) setState(fresh);
        }, waiting ? 2500 : 1500);
        return () => clearInterval(t);
    }, [finished, state.status, state.id, waiting, routes.outbox]);

    // Once per change of status (never per render: a reload re-renders the page,
    // and reloading again from that would loop).
    const doneRef = useRef(onDone);
    doneRef.current = onDone;
    useEffect(() => {
        if (state.status === 'sent' || state.status === 'failed') router.reload({ only: ['overview', 'list', 'thread', 'outbox'] });
        if (state.status === 'sent') {
            const t = setTimeout(() => doneRef.current(), 6000);
            return () => clearTimeout(t);
        }
        if (state.status === 'cancelled') doneRef.current();
        return undefined;
    }, [state.status]);

    const undo = async () => {
        setBusy(true);
        const r = await api('POST', routes.undo.replace('__ID__', state.id));
        setBusy(false);
        if (r.ok) onUndo(r.data.item);
        else setNote(problem(r));
    };
    const retry = async () => {
        let confirm = false;
        if (state.maybe_sent) {
            if (!window.confirm('This message may already have reached them. Send it again anyway?')) return;
            confirm = true;
        }
        setBusy(true);
        const r = await api('POST', routes.retry.replace('__ID__', state.id), { confirm_maybe_sent: confirm });
        setBusy(false);
        if (r.ok) setState((x) => ({ ...x, status: 'queued', attempts: 1, error: null }));
        else setNote(problem(r));
    };

    const seconds = Math.max(0, Math.ceil((sendAt - now) / 1000));

    return (
        <div role="status" aria-live="polite" className="fixed bottom-5 left-1/2 z-50 flex w-[min(560px,calc(100vw-24px))] -translate-x-1/2 items-center gap-3 rounded-xl bg-foreground px-4 py-3 text-sm text-background shadow-2xl">
            {state.status === 'sent'
                ? <CheckCircle2 size={18} className="shrink-0 text-flag-ok" aria-hidden />
                : state.status === 'failed'
                    ? <CircleAlert size={18} className="shrink-0 text-flag-high" aria-hidden />
                    : <LoaderCircle size={18} className="shrink-0 animate-spin opacity-80" aria-hidden />}
            <span className="min-w-0 flex-1">
                {state.status === 'sent' && <>Message sent{state.subject ? `: ${state.subject}` : ''}</>}
                {state.status === 'failed' && <>Not sent. {state.error}</>}
                {waiting && <>Sending in {seconds} s{state.subject ? `: ${state.subject}` : ''}</>}
                {!waiting && !finished && state.status !== 'failed' && <>{state.attempts > 1 && state.error ? `Trying again: ${state.error}` : 'Sending…'}</>}
                {note && <span className="block text-xs opacity-80">{note}</span>}
            </span>
            {waiting && <button type="button" disabled={busy} onClick={undo} className="inline-flex shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1.5 font-semibold text-primary-foreground hover:bg-white/10"><Undo2 size={15} aria-hidden />Undo</button>}
            {state.status === 'failed' && <button type="button" disabled={busy} onClick={retry} className="inline-flex shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1.5 font-semibold hover:bg-white/10"><RotateCcw size={15} aria-hidden />Try again</button>}
            {(state.status === 'sent' || state.status === 'failed') && <button type="button" onClick={onDone} aria-label="Close" className="grid size-7 shrink-0 place-items-center rounded-full hover:bg-white/10"><X size={15} aria-hidden /></button>}
        </div>
    );
}

const OUTBOX_LABEL = { draft: 'Draft', queued: 'Waiting to send', sending: 'Sending', failed: 'Not sent', sent: 'Sent', cancelled: 'Cancelled' };

// Admin → Mail → Outbox: the person's drafts, what is on its way, what did not go, and what went lately.
export function OutboxPanel({ items, routes, onOpenDraft }) {
    const [busy, setBusy] = useState(null);
    const [note, setNote] = useState(null);
    const act = async (item, kind) => {
        let body;
        if (kind === 'retry' && item.maybe_sent) {
            if (!window.confirm('This message may already have reached them. Send it again anyway?')) return;
            body = { confirm_maybe_sent: true };
        }
        if (kind === 'discard' && !window.confirm('Discard this draft?')) return;
        setBusy(item.id);
        const url = kind === 'discard' ? routes.draft.replace('__ID__', item.id) : routes[kind].replace('__ID__', item.id);
        const r = await api(kind === 'discard' ? 'DELETE' : 'POST', url, body);
        setBusy(null);
        setNote(r.ok ? null : problem(r));
        router.reload({ only: ['outbox', 'overview'] });
    };
    if (!items.length) return <p className="px-4 py-10 text-center text-sm text-muted-foreground">Nothing in the outbox. Drafts, messages on their way and anything that could not be sent show here.</p>;

    return (
        <ul>
            {note && <li className="bg-flag-high-bg px-4 py-2 text-sm text-flag-high">{note}</li>}
            {items.map((o) => {
                const to = [...o.to_list, ...o.cc_list, ...o.bcc_list].map((a) => a.name || a.address).join(', ');
                return (
                    <li key={o.id} className="flex flex-wrap items-start gap-3 border-b border-hairline px-4 py-3 last:border-0">
                        <div className="min-w-0 flex-1">
                            <div className="flex items-baseline gap-2">
                                <span className={cn('shrink-0 rounded-sm px-1.5 py-0.5 text-[11px] font-semibold',
                                    o.status === 'failed' ? 'bg-flag-high-bg text-flag-high' : o.status === 'sent' ? 'bg-flag-ok-bg text-flag-ok' : 'bg-muted text-muted-foreground')}>
                                    {OUTBOX_LABEL[o.status] ?? o.status}
                                </span>
                                <span className="min-w-0 flex-1 truncate text-sm font-medium">{o.subject || '(no subject)'}</span>
                                <span className="shrink-0 text-xs text-muted-foreground">{when(o.sent_at || o.updated_at)}</span>
                            </div>
                            <p className="mt-0.5 truncate text-xs text-muted-foreground">{to ? `To ${to}` : 'No recipients yet'} · {o.account_address}</p>
                            {o.error && o.status !== 'sent' && <p className="mt-1 text-xs text-flag-high">{o.error}</p>}
                        </div>
                        <div className="flex shrink-0 gap-1">
                            {o.status === 'draft' && <Button size="sm" variant="outline" onClick={() => onOpenDraft(o)}><PenLine aria-hidden />Continue</Button>}
                            {o.status === 'draft' && <Button size="sm" variant="ghost" disabled={busy === o.id} onClick={() => act(o, 'discard')}><Trash2 aria-hidden />Discard</Button>}
                            {o.status === 'queued' && <Button size="sm" variant="ghost" disabled={busy === o.id} onClick={() => act(o, 'cancel')}><X aria-hidden />Cancel</Button>}
                            {o.status === 'failed' && <Button size="sm" variant="outline" disabled={busy === o.id} onClick={() => act(o, 'retry')}><RotateCcw aria-hidden />Try again</Button>}
                            {o.status === 'failed' && <Button size="sm" variant="ghost" onClick={() => onOpenDraft(o)} title="Open as a new message"><PenLine aria-hidden />Edit</Button>}
                        </div>
                    </li>
                );
            })}
        </ul>
    );
}
