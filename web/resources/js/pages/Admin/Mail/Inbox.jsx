import { Link, router, usePoll } from '@inertiajs/react';
import { Archive, ArrowLeft, CircleAlert, FileText, Flag, Forward, LoaderCircle, Mail, MailOpen, Paperclip, PenLine, RefreshCw, Reply, ReplyAll, RotateCcw, Search, Server, ShieldAlert, ShieldCheck, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import { AccountStatus, AttachmentList, BOX_ICON, BOX_LABEL, MailFrame, MailText, RemoteImagesNote, STATUS, folderIcon, fullWhen, person, when } from '@/components/admin/MailBits';
import { Composer, OutboxPanel, SendToast, api, forwardOf, fromItem, newMessage, problem, replyTo } from '@/components/admin/MailCompose';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { num } from '@/lib/format';
import { cn } from '@/lib/utils';

const BOXES = ['inbox', 'flagged', 'sent', 'drafts', 'archive', 'junk', 'trash', 'all'];
const keep = { preserveState: true, preserveScroll: true };

// Admin → Mail: the mailboxes' mail, read here and kept in step with the
// mail server, and written from here: compose, reply, reply all, forward,
// drafts kept in the mailbox's Drafts folder, and "Undo send".
export default function Inbox({ overview, list, thread, outbox, compose, filters, sync, routes }) {
    const [selected, setSelected] = useState([]);
    const [q, setQ] = useState(filters.q);
    const [busy, setBusy] = useState(false);
    const [writing, setWriting] = useState(null);
    const [toast, setToast] = useState(null);
    const accounts = overview.accounts;
    const folders = overview.folders;
    const canSend = overview.can_send && compose.senders.length > 0;
    const pendingCount = overview.outbox ? overview.outbox.draft + overview.outbox.queued + overview.outbox.sending + overview.outbox.failed : 0;
    const threadFiles = thread ? thread.thread.messages.flatMap((m) => m.attachments) : [];

    const write = useCallback((start) => { setToast((x) => (x && x.status === 'queued' ? x : null)); setWriting(start); }, []);
    const closed = (how) => {
        setWriting(null);
        if (how) router.reload({ only: ['overview', 'thread', 'outbox', 'list'] });
    };
    const sent = (item) => { setWriting(null); setToast(item); router.reload({ only: ['overview', 'thread', 'outbox'] }); };
    const undone = (item) => { setToast(null); setWriting({ ...fromItem(compose, item, threadFiles), title: 'New message' }); router.reload({ only: ['overview', 'thread', 'outbox'] }); };
    const openDraft = (item) => {
        const start = fromItem(compose, item, threadFiles);
        // A message that could not be sent opens as a new copy; the failed one stays in the outbox until discarded.
        write(item.status === 'draft' ? start : { ...start, draftId: null, title: 'New message' });
    };

    // Gmail's keys: c writes a new message; r, a and f answer the open conversation.
    useEffect(() => {
        const onKey = (e) => {
            if (writing || e.metaKey || e.ctrlKey || e.altKey || !canSend) return;
            const el = e.target;
            if (el instanceof HTMLElement && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))) return;
            if (document.querySelector('dialog[open]')) return;
            const last = thread?.thread.messages.filter((m) => !m.draft).at(-1);
            if (e.key === 'c') { e.preventDefault(); write(newMessage(compose)); }
            else if (last && thread.can_send && e.key === 'r') { e.preventDefault(); write(replyTo(compose, thread.thread, last, 'reply')); }
            else if (last && thread.can_send && e.key === 'a') { e.preventDefault(); write(replyTo(compose, thread.thread, last, 'reply_all')); }
            else if (last && thread.can_send && e.key === 'f') { e.preventDefault(); write(forwardOf(compose, thread.thread, last)); }
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    }, [writing, canSend, thread, compose, write]);

    // New mail shows by itself: the list is asked for again every minute.
    usePoll(60000, { only: ['overview', 'list'] }, { keepAlive: false });
    useEffect(() => setSelected([]), [filters.box, filters.folder, filters.account, filters.q, filters.cursor]);

    const go = (params, opts = {}) => router.get(routes.index, clean({ box: filters.box, folder: filters.folder, account: filters.account, q: filters.q, unread: filters.unread || null, ...params }), { ...keep, ...opts });
    const open = (id) => go({ thread: id, cursor: filters.cursor });
    const act = (action, ids, extra = {}) => router.post(routes.actions, { action, thread_ids: ids, ...extra }, {
        ...keep,
        onStart: () => setBusy(true),
        onFinish: () => setBusy(false),
        onSuccess: () => setSelected([]),
    });
    const boxCount = (box) => folders.filter((f) => f.special_use === box).reduce((n, f) => n + (box === 'inbox' ? f.unread : 0), 0);
    const otherFolders = folders.filter((f) => !f.special_use);

    if (accounts.length === 0) {
        return (
            <AdminLayout title="Mail" active="mail">
                <Heading routes={routes} />
                <Card className="px-6 py-10 text-center">
                    <Mail size={28} className="mx-auto text-muted-foreground" aria-hidden />
                    <h2 className="mt-3 text-lg font-semibold">No mailbox connected yet</h2>
                    <p className="mx-auto mt-1 max-w-md text-sm text-muted-foreground">Connect info@pastatrade101.com to read its mail here and on the Makutano Sites phone app.</p>
                    <Button asChild className="mt-5"><Link href={routes.accounts}><Server aria-hidden />Connect a mailbox</Link></Button>
                </Card>
            </AdminLayout>
        );
    }

    return (
        <AdminLayout title="Mail" active="mail">
            <Heading routes={routes} sync={sync} accounts={accounts} busy={busy} title={filters.folder ? (folders.find((f) => f.id === filters.folder)?.name ?? 'Folder') : (BOX_LABEL[filters.box] ?? 'Inbox')} onCompose={canSend ? () => write(newMessage(compose)) : null} />

            <div className="grid gap-4 lg:grid-cols-[210px_minmax(0,1fr)]">
                <nav aria-label="Mail folders" className={cn('min-w-0', thread && 'hidden lg:block')}>
                    <ul className="flex gap-1 overflow-x-auto pb-1 lg:block lg:space-y-0.5 lg:overflow-visible lg:pb-0">
                        {BOXES.map((box) => {
                            const Icon = BOX_ICON[box];
                            const active = !filters.folder && filters.box === box;
                            const count = boxCount(box);
                            return (
                                <li key={box} className="shrink-0">
                                    <button type="button" onClick={() => go({ box, folder: null, cursor: null, thread: null }, { preserveScroll: false })}
                                        className={cn('flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm whitespace-nowrap', active ? 'bg-accent font-semibold text-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}
                                        aria-current={active ? 'page' : undefined}>
                                        <Icon size={16} aria-hidden /><span className="flex-1">{BOX_LABEL[box]}</span>
                                        {count > 0 && <span className="text-xs font-semibold text-foreground tabular-nums">{num(count)}</span>}
                                    </button>
                                </li>
                            );
                        })}
                        {(canSend || pendingCount > 0) && (
                            <li className="shrink-0">
                                <button type="button" onClick={() => go({ box: 'outbox', folder: null, cursor: null, thread: null, q: null, unread: null }, { preserveScroll: false })}
                                    className={cn('flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm whitespace-nowrap', filters.box === 'outbox' ? 'bg-accent font-semibold text-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}
                                    aria-current={filters.box === 'outbox' ? 'page' : undefined} title="Your drafts, messages on their way and anything that could not be sent">
                                    {(() => { const Icon = BOX_ICON.outbox; return <Icon size={16} aria-hidden />; })()}<span className="flex-1">Outbox</span>
                                    {overview.outbox?.failed > 0
                                        ? <span className="text-xs font-semibold text-flag-high tabular-nums" title="Not sent">{num(overview.outbox.failed)}</span>
                                        : pendingCount > 0 && <span className="text-xs tabular-nums">{num(pendingCount)}</span>}
                                </button>
                            </li>
                        )}
                        {otherFolders.map((f) => {
                            const Icon = folderIcon(null);
                            const active = filters.folder === f.id;
                            return (
                                <li key={f.id} className="shrink-0">
                                    <button type="button" onClick={() => go({ box: 'all', folder: f.id, cursor: null, thread: null })}
                                        className={cn('flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm whitespace-nowrap', active ? 'bg-accent font-semibold text-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}>
                                        <Icon size={16} aria-hidden /><span className="flex-1 truncate">{f.name}</span>
                                        {f.unread > 0 && <span className="text-xs font-semibold text-foreground tabular-nums">{num(f.unread)}</span>}
                                    </button>
                                </li>
                            );
                        })}
                        {overview.tests > 0 && (
                            <li className="shrink-0 lg:mt-3">
                                <button type="button" onClick={() => go({ box: 'tests', folder: null, cursor: null, thread: null })}
                                    className={cn('flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-sm whitespace-nowrap', filters.box === 'tests' ? 'bg-accent font-semibold text-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground')}
                                    title="Replies to the weekly contact-form tests (SITE MONITOR TEST), kept out of the inbox">
                                    {(() => { const Icon = BOX_ICON.tests; return <Icon size={16} aria-hidden />; })()}<span className="flex-1">Test messages</span>
                                    <span className="text-xs tabular-nums">{num(overview.tests)}</span>
                                </button>
                            </li>
                        )}
                    </ul>
                    {accounts.length > 0 && (
                        <ul className="mt-4 hidden space-y-2 lg:block">
                            {accounts.map((a) => (
                                <li key={a.id} className="rounded-lg bg-muted/60 px-3 py-2 text-xs">
                                    <div className="truncate font-medium text-foreground">{a.email_address}</div>
                                    <div className="mt-1 flex items-center gap-1.5"><AccountStatus status={a.status} />{a.syncing && <LoaderCircle size={12} className="animate-spin text-muted-foreground" aria-label="Reading now" />}</div>
                                    {a.status === 'error' && a.last_error && <p className="mt-1 text-flag-high">{a.last_error}</p>}
                                </li>
                            ))}
                        </ul>
                    )}
                </nav>

                <div className={cn('grid min-w-0 gap-4', thread && 'xl:grid-cols-[minmax(280px,360px)_minmax(0,1fr)]')}>
                    {filters.box === 'outbox' ? (
                        <Card className="min-w-0 self-start overflow-hidden">
                            <div className="border-b border-hairline px-4 py-3">
                                <h2 className="text-sm font-semibold">Outbox</h2>
                                <p className="text-xs text-muted-foreground">Your drafts, messages on their way, anything that could not be sent, and what went out in the last two days.</p>
                            </div>
                            <OutboxPanel items={outbox ?? []} routes={routes} onOpenDraft={openDraft} />
                        </Card>
                    ) : (
                    <Card className={cn('min-w-0 self-start overflow-hidden', thread && 'hidden xl:block')}>
                        <form className="flex items-center gap-2 border-b border-hairline p-3" onSubmit={(e) => { e.preventDefault(); go({ q: q || null, cursor: null, thread: null }); }}>
                            <div className="relative flex-1">
                                <Search size={15} aria-hidden className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-muted-foreground" />
                                <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search words, sender, file name" className="h-9 pl-9" aria-label="Search mail" />
                            </div>
                            <label className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
                                <input type="checkbox" checked={filters.unread} onChange={(e) => go({ unread: e.target.checked || null, cursor: null, thread: null })} />Unread
                            </label>
                        </form>
                        {selected.length > 0 && (
                            <div className="flex flex-wrap items-center gap-1 border-b border-hairline bg-muted/50 px-3 py-2 text-xs">
                                <span className="mr-1 font-medium">{selected.length} selected</span>
                                <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('read', selected)}><MailOpen aria-hidden />Read</Button>
                                <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('unread', selected)}><Mail aria-hidden />Unread</Button>
                                {filters.box !== 'archive' && <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('archive', selected)}><Archive aria-hidden />Archive</Button>}
                                {filters.box !== 'junk' && <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('spam', selected)}><ShieldAlert aria-hidden />Junk</Button>}
                                {filters.box !== 'trash' && <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('trash', selected)}><Trash2 aria-hidden />Trash</Button>}
                            </div>
                        )}
                        {list.threads.length === 0 ? (
                            <p className="px-4 py-10 text-center text-sm text-muted-foreground">{filters.q ? 'Nothing matches this search.' : 'No mail here.'}</p>
                        ) : (
                            <ul>
                                {list.threads.map((t) => {
                                    const unread = t.unread_count > 0;
                                    const isOpen = thread?.thread.id === t.id;
                                    const checked = selected.includes(t.id);
                                    return (
                                        <li key={t.id} className={cn('flex gap-3 border-b border-hairline px-3 py-3 last:border-0', isOpen ? 'bg-accent' : 'hover:bg-muted/60')}>
                                            <input type="checkbox" className="mt-1 shrink-0" checked={checked} aria-label={`Select ${t.subject}`}
                                                onChange={(e) => setSelected(e.target.checked ? [...selected, t.id] : selected.filter((x) => x !== t.id))} />
                                            <button type="button" onClick={() => open(t.id)} className="min-w-0 flex-1 text-left">
                                                <div className="flex items-baseline gap-2">
                                                    <span className={cn('min-w-0 flex-1 truncate text-sm', unread ? 'font-semibold text-foreground' : 'text-foreground/90')}>
                                                        {t.participants.join(', ') || t.account_address}
                                                        {t.message_count > 1 && <span className="ml-1 text-xs font-normal text-muted-foreground">{t.message_count}</span>}
                                                    </span>
                                                    <span className={cn('shrink-0 text-xs tabular-nums', unread ? 'font-semibold text-foreground' : 'text-muted-foreground')}>{when(t.last_message_at)}</span>
                                                </div>
                                                <div className="mt-0.5 flex items-center gap-1.5">
                                                    {unread && <span className="size-2 shrink-0 rounded-full bg-primary" aria-label="Unread" />}
                                                    <span className={cn('min-w-0 flex-1 truncate text-sm', unread ? 'font-medium text-foreground' : 'text-foreground/80')}>{t.subject}</span>
                                                    {t.has_attachments && <Paperclip size={13} className="shrink-0 text-muted-foreground" aria-label="Has attachments" />}
                                                    {t.flagged && <Flag size={13} className="shrink-0 fill-current text-primary" aria-label="Flagged" />}
                                                </div>
                                                <div className="mt-0.5 truncate text-xs text-muted-foreground">{t.snippet}</div>
                                            </button>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                        {(list.next_cursor || filters.cursor) && (
                            <div className="flex justify-between gap-2 border-t border-hairline p-3">
                                {filters.cursor ? <Button size="sm" variant="outline" onClick={() => go({ cursor: null, thread: null })}>Newest</Button> : <span />}
                                {list.next_cursor && <Button size="sm" variant="outline" onClick={() => go({ cursor: list.next_cursor, thread: null })}>Older</Button>}
                            </div>
                        )}
                    </Card>
                    )}

                    {thread && filters.box !== 'outbox' && (
                        <ThreadPane data={thread} routes={routes} busy={busy} act={act} compose={compose} write={write} openDraft={openDraft}
                            back={() => go({ thread: null, cursor: filters.cursor })} images={(ids) => go({ thread: thread.thread.id, cursor: filters.cursor, images: ids })} />
                    )}
                </div>
            </div>

            {writing && <Composer key={writing.key} start={writing} compose={compose} routes={routes} onClose={closed} onSent={sent} />}
            {toast && <SendToast key={toast.id} item={toast} routes={routes} onUndo={undone} onDone={() => setToast(null)} />}
        </AdminLayout>
    );
}

function Heading({ routes, sync, accounts = [], busy = false, onCompose = null, title = 'Inbox' }) {
    const reading = accounts.some((a) => a.syncing);
    return (
        <div className="report-heading">
            <div>
                <p className="report-kicker">Mail</p>
                <h1>{title}</h1>
                <p>{accounts.length > 0 ? `${accounts.map((a) => a.email_address).join(', ')}, kept in step with the mail server. Changes reach webmail within a minute.` : 'The business mailboxes, read here and on the phone app.'}</p>
            </div>
            <div className="flex flex-wrap gap-2">
                {accounts.length > 0 && (
                    <Button variant="outline" disabled={busy || sync?.on === false} onClick={() => router.post(routes.sync, {}, keep)}>
                        <RefreshCw className={reading ? 'animate-spin' : ''} aria-hidden />Check now
                    </Button>
                )}
                <Button variant="outline" asChild><Link href={routes.accounts}><Server aria-hidden />Mailboxes</Link></Button>
                {onCompose && <Button onClick={onCompose} title="Write a new message (c)"><PenLine aria-hidden />Compose</Button>}
            </div>
        </div>
    );
}

function ThreadPane({ data, routes, busy, act, back, images, compose, write, openDraft }) {
    const t = data.thread;
    const last = t.messages.filter((m) => !m.draft).at(-1);
    const inJunk = t.messages.every((m) => m.folders.some((f) => f.special_use === 'junk'));
    const inTrash = t.messages.every((m) => m.folders.some((f) => f.special_use === 'trash'));
    const canSend = data.can_send && compose.senders.length > 0;
    const own = new Set(compose.own);
    const many = (m) => [...m.to, ...m.cc].filter((a) => !own.has((a.address || '').toLowerCase())).length + (m.outbound ? 0 : 1) > 1;
    const answer = (m, mode) => write(mode === 'forward' ? forwardOf(compose, t, m) : replyTo(compose, t, m, mode));
    const ownDrafts = data.drafts ?? [];
    const pending = data.outbox ?? [];
    const [expanded, setExpanded] = useState(() => new Set(t.messages.filter((m, i) => i === t.messages.length - 1 || !m.seen).map((m) => m.id)));
    useEffect(() => setExpanded(new Set(t.messages.filter((m, i) => i === t.messages.length - 1 || !m.seen).map((m) => m.id))), [t.id, t.messages.length]);
    const ids = [t.id];

    return (
        <Card className="min-w-0 self-start overflow-hidden">
            <div className="flex flex-wrap items-center gap-1 border-b border-hairline px-3 py-2">
                <Button size="sm" variant="ghost" onClick={back} className="xl:hidden"><ArrowLeft aria-hidden />Back</Button>
                {!t.messages.some((m) => m.folders.some((f) => f.special_use === 'archive')) && <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('archive', ids)}><Archive aria-hidden />Archive</Button>}
                {inJunk
                    ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('not_spam', ids)}><ShieldCheck aria-hidden />Not junk</Button>
                    : <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('spam', ids)}><ShieldAlert aria-hidden />Junk</Button>}
                {inTrash
                    ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => { if (window.confirm('Delete this conversation for good, here and on the mail server? This cannot be undone.')) act('delete', ids); }}><Trash2 aria-hidden />Delete for good</Button>
                    : <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('trash', ids)}><Trash2 aria-hidden />Trash</Button>}
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => act('unread', ids)}><Mail aria-hidden />Unread</Button>
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => act(t.flagged ? 'unflag' : 'flag', ids)}><Flag className={t.flagged ? 'fill-current text-primary' : ''} aria-hidden />{t.flagged ? 'Unflag' : 'Flag'}</Button>
                <Select aria-label="Conversation status" className="ml-auto h-8 w-auto text-[13px]" value={t.status}
                    onChange={(e) => router.patch(routes.status.replace('__ID__', t.id), { status: e.target.value }, keep)}>
                    {STATUS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
                </Select>
            </div>
            <div className="px-4 pt-4 pb-2">
                <h2 className="text-lg leading-snug font-semibold [overflow-wrap:anywhere]">{t.subject}</h2>
                <p className="mt-0.5 text-xs text-muted-foreground">{t.message_count} {t.message_count === 1 ? 'message' : 'messages'} · {t.account_address}</p>
            </div>
            <ol className="px-2 pb-2">
                {t.messages.map((m) => {
                    const isOpen = expanded.has(m.id);
                    return (
                        <li key={m.id} className="rounded-xl px-2 py-3 [&+&]:mt-1">
                            <button type="button" className="flex w-full items-start gap-3 text-left" aria-expanded={isOpen}
                                onClick={() => { const next = new Set(expanded); isOpen ? next.delete(m.id) : next.add(m.id); setExpanded(next); }}>
                                <span className={cn('grid size-9 shrink-0 place-items-center rounded-full text-sm font-semibold', m.outbound ? 'bg-primary/15 text-primary' : 'bg-muted text-foreground')} aria-hidden>
                                    {(m.from_name || m.from_address || '?').slice(0, 1).toUpperCase()}
                                </span>
                                <span className="min-w-0 flex-1">
                                    <span className="flex items-baseline gap-2">
                                        <span className="min-w-0 flex-1 truncate text-sm font-semibold">
                                            {m.draft && <span className="mr-1.5 font-semibold text-flag-high">Draft</span>}
                                            {m.from_name || m.from_address}{m.from_name && <span className="ml-1.5 font-normal text-muted-foreground">{m.from_address}</span>}
                                        </span>
                                        <span className="shrink-0 text-xs text-muted-foreground" title={fullWhen(m.received_at)}>{when(m.received_at)}</span>
                                    </span>
                                    {isOpen
                                        ? <span className="mt-0.5 block truncate text-xs text-muted-foreground">To {m.to.map(person).join(', ') || '—'}{m.cc.length > 0 && ` · Cc ${m.cc.map(person).join(', ')}`}</span>
                                        : <span className="mt-0.5 block truncate text-xs text-muted-foreground">{(m.body_text || '').slice(0, 140)}</span>}
                                </span>
                            </button>
                            {isOpen && (
                                <div className="mt-3 sm:pl-12">
                                    {m.remote_images > 0 && !m.images_shown && <RemoteImagesNote count={m.remote_images} onShow={() => images(m.id)} />}
                                    {m.html ? <MailFrame html={m.html} title={`Message from ${m.from_name || m.from_address}`} /> : <MailText text={m.body_text} />}
                                    <AttachmentList attachments={m.attachments} href={(id) => routes.attachment.replace('__ID__', id)} />
                                    {canSend && !m.draft && (
                                        <div className="mt-3 flex flex-wrap gap-1">
                                            <Button size="sm" variant="ghost" onClick={() => answer(m, 'reply')}><Reply aria-hidden />Reply</Button>
                                            {many(m) && <Button size="sm" variant="ghost" onClick={() => answer(m, 'reply_all')}><ReplyAll aria-hidden />Reply all</Button>}
                                            <Button size="sm" variant="ghost" onClick={() => answer(m, 'forward')}><Forward aria-hidden />Forward</Button>
                                        </div>
                                    )}
                                    {m.draft && m.outbox_draft_id && (() => {
                                        const d = ownDrafts.find((x) => x.id === m.outbox_draft_id);
                                        return d ? <Button size="sm" variant="outline" className="mt-3" onClick={() => openDraft(d)}><PenLine aria-hidden />Continue this draft</Button> : null;
                                    })()}
                                </div>
                            )}
                        </li>
                    );
                })}
            </ol>
            {(pending.length > 0 || ownDrafts.length > 0) && (
                <ul className="mx-4 mb-3 grid gap-2">
                    {pending.map((o) => <PendingRow key={o.id} item={o} routes={routes} />)}
                    {ownDrafts.filter((d) => !t.messages.some((m) => m.outbox_draft_id === d.id)).map((d) => (
                        <li key={d.id} className="flex flex-wrap items-center gap-2 rounded-lg bg-muted px-3 py-2 text-sm">
                            <FileText size={15} className="shrink-0 text-muted-foreground" aria-hidden />
                            <span className="min-w-0 flex-1 truncate"><span className="font-semibold text-flag-high">Draft</span> · {(d.body_text || '').trim().split('\n')[0] || d.subject || '(empty)'}</span>
                            <Button size="sm" variant="outline" onClick={() => openDraft(d)}><PenLine aria-hidden />Continue</Button>
                        </li>
                    ))}
                </ul>
            )}
            {last && (
                <div className="flex flex-wrap items-center gap-2 border-t border-hairline px-4 py-3">
                    {canSend ? (
                        <>
                            <Button size="sm" variant="outline" onClick={() => answer(last, 'reply')} title="Reply (r)"><Reply aria-hidden />Reply</Button>
                            {many(last) && <Button size="sm" variant="outline" onClick={() => answer(last, 'reply_all')} title="Reply all (a)"><ReplyAll aria-hidden />Reply all</Button>}
                            <Button size="sm" variant="outline" onClick={() => answer(last, 'forward')} title="Forward (f)"><Forward aria-hidden />Forward</Button>
                        </>
                    ) : (
                        <span className="text-xs text-muted-foreground">This mailbox is read only here: add its outgoing server (SMTP) in Mailboxes to reply from the portal.</span>
                    )}
                </div>
            )}
        </Card>
    );
}

// A message of this conversation on its way, or one that could not be sent.
function PendingRow({ item, routes }) {
    const [busy, setBusy] = useState(false);
    const [note, setNote] = useState(null);
    const failed = item.status === 'failed';
    const retry = async () => {
        let body;
        if (item.maybe_sent) {
            if (!window.confirm('This message may already have reached them. Send it again anyway?')) return;
            body = { confirm_maybe_sent: true };
        }
        setBusy(true);
        const r = await api('POST', routes.retry.replace('__ID__', item.id), body);
        setBusy(false);
        setNote(r.ok ? null : problem(r));
        router.reload({ only: ['thread', 'overview'] });
    };
    const to = (item.to ?? []).map((a) => a.name || a.address).join(', ');
    return (
        <li className={cn('flex flex-wrap items-center gap-2 rounded-lg px-3 py-2 text-sm', failed ? 'bg-flag-high-bg' : 'bg-muted')}>
            {failed ? <CircleAlert size={15} className="shrink-0 text-flag-high" aria-hidden /> : <LoaderCircle size={15} className="shrink-0 animate-spin text-muted-foreground" aria-hidden />}
            <span className="min-w-0 flex-1">
                <span className={cn('font-semibold', failed && 'text-flag-high')}>{failed ? 'Not sent' : item.status === 'queued' && item.attempts > 0 ? 'Trying again' : 'Sending'}</span>
                <span className="text-muted-foreground"> · to {to || '—'}</span>
                {item.error && <span className="block text-xs text-flag-high">{item.error}</span>}
                {note && <span className="block text-xs text-flag-high">{note}</span>}
            </span>
            {failed && <Button size="sm" variant="outline" disabled={busy} onClick={retry}><RotateCcw aria-hidden />Try again</Button>}
        </li>
    );
}

function clean(params) {
    return Object.fromEntries(Object.entries(params).filter(([, v]) => v !== null && v !== undefined && v !== '' && v !== false));
}
