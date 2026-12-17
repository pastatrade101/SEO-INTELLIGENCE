import { Link, router } from '@inertiajs/react';
import { CheckCircle2, CircleAlert, FileText, Images, MessageCircle, RotateCcw } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import ConfirmDialog from '@/components/admin/ConfirmDialog';
import Pager from '@/components/admin/Pager';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { ago, num } from '@/lib/format';

const FILTERS = [
    ['all', 'All chats'],
    ['requests', 'Requests sent'],
    ['person', 'Over to you'],
    ['unfinished', 'Unfinished'],
    ['active', 'In progress'],
    ['stopped', 'Said stop'],
];

// Why a chat is with a person, in the owner's words.
const PERSON = {
    asked: 'Asked for you',
    media: 'Sent a voice note or file',
    stuck: 'The assistant could not help',
    limit: 'Long chat, over to you',
    person_replied: 'You are answering',
};

function status(c) {
    switch (c.status) {
        case 'submitted': return <Badge variant="ok">Request sent</Badge>;
        case 'human': return <Badge variant="high">{PERSON[c.reason] ?? 'Over to you'}</Badge>;
        case 'abandoned': return <Badge variant="medium">{c.reason === 'released' ? 'Assistant back on' : 'Unfinished'}</Badge>;
        case 'stopped': return <Badge variant="default">Said stop</Badge>;
        default: return <Badge variant="info">In progress</Badge>;
    }
}

const SCORE = { hot: ['Hot', 'critical'], warm: ['Warm', 'medium'], cold: ['Exploring', 'default'] };

function Stat({ label, value, note }) {
    return <div><span>{label}</span><strong className="tabular-nums">{value}</strong>{note && <small>{note}</small>}</div>;
}

function Bars({ title, note, rows, empty }) {
    const max = Math.max(1, ...rows.map((r) => r.count));
    return (
        <section className="rounded-lg bg-muted/60 p-4">
            <h3 className="text-sm font-semibold">{title}</h3>
            {note && <p className="mt-0.5 text-xs text-muted-foreground">{note}</p>}
            {rows.length === 0 ? <p className="mt-3 text-sm text-muted-foreground">{empty}</p> : (
                <ol className="mt-3 space-y-2">
                    {rows.map((r) => (
                        <li key={r.label} className="grid grid-cols-[minmax(0,9rem)_1fr_auto] items-center gap-3 text-sm">
                            <span className="truncate">{r.label}</span>
                            <span className="h-2 rounded-full bg-background"><span className="block h-2 rounded-full bg-primary" style={{ width: `${(r.count / max) * 100}%` }} /></span>
                            <span className="tabular-nums text-muted-foreground">{num(r.count)}</span>
                        </li>
                    ))}
                </ol>
            )}
        </section>
    );
}

function Setup({ setup }) {
    const items = [
        [setup.connect, 'Makutano Connect key', 'MAKUTANO_CONNECT_KEY is not set.'],
        [setup.inbox, 'WhatsApp inbox on', 'SITE_APP_WHATSAPP is off.'],
        [setup.webhook, 'Webhook from Connect', 'Run php artisan whatsapp:webhook --register on the server.'],
        [setup.alerts, 'Alerts to your WhatsApp', 'SITE_ALERT_WHATSAPP and its template are not set: leads only reach the phone app and this page.'],
        [setup.on, 'Assistant answering', 'WHATSAPP_ASSISTANT is off: customers get no automatic answers.'],
    ];
    const ready = items.every(([ok]) => ok);
    return (
        <Card className="p-4">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h3 className="text-sm font-semibold">{ready ? 'Everything is set up' : 'Set-up'}</h3>
                <span className="text-xs text-muted-foreground">
                    {setup.last_event ? `Last event from Connect ${ago(setup.last_event)}` : 'No event from Connect yet'}
                    {setup.waiting > 0 && ` · ${num(setup.waiting)} waiting`}
                </span>
            </div>
            <ul className="mt-3 grid gap-2 sm:grid-cols-2 lg:grid-cols-5">
                {items.map(([ok, label, fix]) => (
                    <li key={label} className="flex items-start gap-2 text-sm" title={ok ? undefined : fix}>
                        {ok ? <CheckCircle2 size={16} className="mt-0.5 shrink-0 text-flag-ok" aria-hidden /> : <CircleAlert size={16} className="mt-0.5 shrink-0 text-flag-high" aria-hidden />}
                        <span><span className="block">{label}</span>{!ok && <small className="block text-xs text-muted-foreground">{fix}</small>}</span>
                    </li>
                ))}
            </ul>
            {setup.failed > 0 && (
                <p className="mt-3 rounded-md bg-flag-high-bg px-3 py-2 text-sm text-flag-high">
                    {num(setup.failed)} {setup.failed === 1 ? 'reply' : 'replies'} could not be sent this week{setup.last_error ? `. Last: ${setup.last_error}` : '.'}
                </p>
            )}
        </Card>
    );
}

export default function WhatsApp({ chats, filters, stats, setup, work }) {
    const [release, setRelease] = useState(null);
    const [busy, setBusy] = useState(false);
    const show = (value) => router.get(window.location.pathname, value === 'all' ? {} : { show: value }, { preserveState: true, preserveScroll: true });
    const rate = stats.chats > 0 ? Math.round((stats.requests / stats.chats) * 100) : null;

    return (
        <AdminLayout title="WhatsApp assistant" active="whatsapp">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">WhatsApp</p>
                        <h1>WhatsApp assistant</h1>
                    </div>
                    <div>
                        <Button variant="outline" asChild>
                            <Link href={work.url}><Images aria-hidden />Our work <span className="tabular-nums text-muted-foreground">{num(work.count)}</span></Link>
                        </Button>
                    </div>
                </div>
                <p className="mt-2">Customers who write to the business number are guided, one question at a time, to a request. Requests also appear under Quote requests. Once you reply in a chat, the assistant steps aside.</p>
                {work.failing > 0 && (
                    <div className="mt-3 rounded-md bg-flag-high-bg px-3 py-2 text-sm text-flag-high">WhatsApp could not send {work.failing === 1 ? 'one work sample' : `${num(work.failing)} work samples`}, so the assistant skips {work.failing === 1 ? 'it' : 'them'}. <Link href={work.url} className="font-medium underline underline-offset-2">See Our work</Link></div>
                )}
            </header>

            <Setup setup={setup} />

            <div className="overview-stats admin-stats mt-6">
                <Stat label="Chats, last 30 days" value={num(stats.chats)} note={stats.active ? `${num(stats.active)} in progress` : null} />
                <Stat label="Requests sent" value={num(stats.requests)} note={rate !== null ? `${rate}% of chats` : null} />
                <Stat label="Hot leads" value={num(stats.hot)} note="Want to start this month" />
                <Stat label="Over to you" value={num(stats.person)} note={stats.unfinished ? `${num(stats.unfinished)} unfinished` : null} />
            </div>

            <div className="mt-6 grid gap-4 md:grid-cols-2">
                <Bars title="What they asked for" note="Last 30 days" rows={stats.services} empty="No chats yet." />
                <Bars title="Where unfinished chats stopped" note="The question customers left at" rows={stats.stopped_at} empty="No unfinished chats." />
            </div>

            <div className="mt-8 mb-3 flex flex-wrap items-center justify-between gap-3">
                <h2 className="text-lg font-semibold">{filters.lead ? 'One chat' : 'Chats'}</h2>
                {filters.lead ? <Link href={window.location.pathname} className="text-sm text-primary">Show all chats</Link> : (
                    <div className="flex flex-wrap gap-1.5" role="group" aria-label="Show">
                        {FILTERS.map(([value, label]) => (
                            <Button key={value} size="sm" variant={filters.show === value ? 'default' : 'outline'} onClick={() => show(value)} aria-pressed={filters.show === value}>{label}</Button>
                        ))}
                    </div>
                )}
            </div>

            <Card>
                {chats.rows.length === 0 ? <p className="px-4 py-6 text-sm text-muted-foreground">No chats here yet.</p> : (
                    <ul>
                        {chats.rows.map((c) => (
                            <li key={c.id} className="grid gap-3 border-b border-hairline px-4 py-4 last:border-0 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)_auto]">
                                <div className="min-w-0">
                                    <div className="font-medium">{c.name ?? c.phone}</div>
                                    {c.profile && c.profile !== c.name && <div className="text-xs text-muted-foreground">WhatsApp name: {c.profile}</div>}
                                    <a href={c.wa} target="_blank" rel="noreferrer" className="mt-1 flex items-center gap-1.5 text-sm text-primary"><MessageCircle size={14} aria-hidden />{c.phone}</a>
                                    <div className="mt-1 text-xs text-muted-foreground">{ago(c.created_at)} · {c.language} · {num(c.messages)} assistant messages</div>
                                </div>
                                <div className="min-w-0 text-sm">
                                    {c.answers.length === 0 ? <p className="text-muted-foreground">No service chosen.</p> : (
                                        <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
                                            {c.answers.map((a) => <div key={a.label} className="contents"><dt className="text-muted-foreground">{a.label}</dt><dd className="min-w-0 break-words">{a.value}</dd></div>)}
                                        </dl>
                                    )}
                                    {c.step && <p className="mt-2 text-xs text-muted-foreground">{c.status === 'active' ? 'Now at' : 'Stopped at'}: {c.step}</p>}
                                    <div className="mt-2 flex flex-wrap gap-3 text-xs">
                                        {c.quote && <Link href={c.quote} className="inline-flex items-center gap-1 text-primary"><FileText size={13} aria-hidden />In quote requests</Link>}
                                        {c.report && <a href={c.report} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 text-primary"><FileText size={13} aria-hidden />Free check</a>}
                                    </div>
                                </div>
                                <div className="flex flex-col items-start gap-2 md:items-end">
                                    <div className="flex flex-wrap gap-1.5">{status(c)}{c.score && <Badge variant={SCORE[c.score][1]}>{SCORE[c.score][0]}</Badge>}</div>
                                    {c.last_at && <span className="text-xs text-muted-foreground">Last message {ago(c.last_at)}</span>}
                                    {c.can_release && (
                                        <Button size="sm" variant="outline" onClick={() => setRelease(c)}><RotateCcw aria-hidden />Let the assistant answer</Button>
                                    )}
                                </div>
                            </li>
                        ))}
                    </ul>
                )}
                <Pager page={chats} noun="chats" />
            </Card>

            {release && (
                <ConfirmDialog
                    open
                    title={`Let the assistant answer ${release.name ?? release.phone} again?`}
                    confirmLabel="Let it answer"
                    busy={busy}
                    onConfirm={() => { setBusy(true); router.post(release.release, {}, { preserveScroll: true, onFinish: () => { setBusy(false); setRelease(null); } }); }}
                    onCancel={() => setRelease(null)}
                >
                    From their next message, the assistant greets them and guides them to a request, even if you wrote to them lately.
                </ConfirmDialog>
            )}
        </AdminLayout>
    );
}
