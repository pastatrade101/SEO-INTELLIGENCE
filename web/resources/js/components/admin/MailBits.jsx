import { Archive, File, Flag, Folder, Image as ImageIcon, Inbox, Mail, Paperclip, Send, SendHorizontal, ShieldAlert, Trash2, TestTube2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { cn } from '@/lib/utils';

// Pieces of Admin → Mail.

export const BOX_ICON = { inbox: Inbox, sent: Send, drafts: File, archive: Archive, junk: ShieldAlert, trash: Trash2, flagged: Flag, all: Mail, tests: TestTube2, outbox: SendHorizontal };
export const BOX_LABEL = { inbox: 'Inbox', sent: 'Sent', drafts: 'Drafts', archive: 'Archive', junk: 'Junk', trash: 'Trash', flagged: 'Flagged', all: 'All mail', tests: 'Test messages', outbox: 'Outbox' };
export const folderIcon = (use) => BOX_ICON[use] ?? Folder;

export const STATUS = [['open', 'Open'], ['pending', 'Waiting'], ['closed', 'Done']];

// "14:05" today, "12 Dec" this year, "12 Dec 2025" before.
export function when(iso) {
    if (!iso) return '';
    const d = new Date(iso);
    const now = new Date();
    if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
    const opts = d.getFullYear() === now.getFullYear() ? { day: 'numeric', month: 'short' } : { day: 'numeric', month: 'short', year: 'numeric' };
    return d.toLocaleDateString('en-GB', opts);
}

export function fullWhen(iso) {
    if (!iso) return '';
    return new Date(iso).toLocaleString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

export function bytes(n) {
    if (!n) return '0 KB';
    if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
    return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export const person = (p) => (p.name ? `${p.name} <${p.address}>` : p.address);

// An e-mail's HTML, already made safe on the server, in a sandboxed frame:
// no scripts run, links open in a new tab, and the page's styles cannot leak
// in or out. Same-origin (without scripts) only so the frame's height can be
// read and the e-mail shows at its full length.
export function MailFrame({ html, title }) {
    const ref = useRef(null);
    const [height, setHeight] = useState(160);
    const doc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: https: http:; style-src 'unsafe-inline'; font-src data:"><base target="_blank"><style>html,body{margin:0;background:#fff;color:#1f2933;font:14px/1.55 'IBM Plex Sans',system-ui,sans-serif;overflow-wrap:anywhere}body{padding:2px}img{max-width:100%;height:auto}table{max-width:100%}a{color:#b25a08}blockquote{margin:0 0 0 .4em;padding:.2em .8em;background:#f5f6f7;border-radius:6px;color:#56636f}</style></head><body>${html}</body></html>`;

    useEffect(() => {
        const frame = ref.current;
        if (!frame) return undefined;
        const measure = () => {
            const body = frame.contentDocument?.body;
            if (body) setHeight(Math.min(Math.max(body.scrollHeight + 8, 60), 6000));
        };
        frame.addEventListener('load', measure);
        const timer = setInterval(measure, 800);
        const stop = setTimeout(() => clearInterval(timer), 6000);
        return () => { frame.removeEventListener('load', measure); clearInterval(timer); clearTimeout(stop); };
    }, [html]);

    return (
        <iframe
            ref={ref}
            title={title}
            srcDoc={doc}
            sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
            referrerPolicy="no-referrer"
            className="block w-full rounded-lg bg-white"
            style={{ height }}
        />
    );
}

// Plain text with quoted lines ("> …") folded away until asked for.
export function MailText({ text }) {
    const [open, setOpen] = useState(false);
    const lines = (text || '').split('\n');
    const firstQuote = lines.findIndex((l, i) => l.trimStart().startsWith('>') && lines.slice(i).every((x) => x.trim() === '' || x.trimStart().startsWith('>')));
    const main = firstQuote > 0 ? lines.slice(0, firstQuote).join('\n').trimEnd() : text;
    const quoted = firstQuote > 0 ? lines.slice(firstQuote).join('\n') : '';

    return (
        <div className="text-[14px] leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere]">
            {main || <span className="text-muted-foreground">(no text)</span>}
            {quoted && (
                <div className="mt-2">
                    <button type="button" onClick={() => setOpen(!open)} className="rounded-md bg-muted px-2 py-0.5 text-xs text-muted-foreground hover:text-foreground" aria-expanded={open}>
                        {open ? 'Hide quoted text' : '··· Show quoted text'}
                    </button>
                    {open && <div className="mt-2 text-muted-foreground">{quoted}</div>}
                </div>
            )}
        </div>
    );
}

export function RemoteImagesNote({ count, onShow }) {
    return (
        <div className="mb-2 flex flex-wrap items-center gap-2 rounded-lg bg-muted px-3 py-2 text-xs text-muted-foreground">
            <ImageIcon size={14} aria-hidden />
            <span>{count === 1 ? '1 picture from the internet is' : `${count} pictures from the internet are`} held back (they can tell the sender you opened this).</span>
            <button type="button" onClick={onShow} className="font-medium text-primary hover:underline">Show pictures</button>
        </div>
    );
}

export function AttachmentList({ attachments, href }) {
    const files = attachments.filter((a) => !a.inline || !a.content_type.startsWith('image/'));
    if (files.length === 0) return null;
    return (
        <ul className="mt-3 flex flex-wrap gap-2">
            {files.map((a) => (
                <li key={a.id}>
                    <a href={href(a.id)} className="inline-flex max-w-72 items-center gap-2 rounded-lg bg-muted px-3 py-2 text-sm hover:bg-accent" download>
                        <Paperclip size={14} aria-hidden className="shrink-0" />
                        <span className="truncate">{a.filename}</span>
                        <span className="shrink-0 text-xs text-muted-foreground">{bytes(a.size_bytes)}</span>
                    </a>
                </li>
            ))}
        </ul>
    );
}

export function AccountStatus({ status }) {
    const map = {
        connected: ['Connected', 'bg-flag-ok-bg text-flag-ok'],
        pending: ['Connecting', 'bg-muted text-muted-foreground'],
        error: ['Needs attention', 'bg-flag-high-bg text-flag-high'],
        paused: ['Paused', 'bg-muted text-muted-foreground'],
    };
    const [label, cls] = map[status] ?? [status, 'bg-muted text-muted-foreground'];
    return <span className={cn('inline-flex items-center rounded-sm px-1.5 py-0.5 text-[11px] font-semibold tracking-wide uppercase', cls)}>{label}</span>;
}
