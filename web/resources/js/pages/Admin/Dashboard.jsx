import { Link, usePage } from '@inertiajs/react';
import { ArrowRight, PauseCircle, PlayCircle } from 'lucide-react';
import AdminLayout from '@/components/admin/AdminLayout';
import CheckTable from '@/components/admin/CheckTable';
import { DeliveryStatus } from '@/components/admin/CheckStatus';
import { Badge } from '@/components/ui/badge';
import { ago, num, shortDate } from '@/lib/format';

function Stat({ label, value, note }) {
    return <div><span>{label}</span><strong className="tabular-nums">{num(value)}</strong>{note && <small>{note}</small>}</div>;
}

function Panel({ title, note, href, linkLabel, children }) {
    return (
        <section className="overview-priorities">
            <div className="overview-priorities-heading">
                <div><h3>{title}</h3>{note && <p>{note}</p>}</div>
                {href && <Link href={href} className="flex items-center gap-1.5 text-xs font-semibold text-foreground">{linkLabel}<ArrowRight size={14} aria-hidden /></Link>}
            </div>
            <div className="border-t border-hairline">{children}</div>
        </section>
    );
}

export default function Dashboard({ stats, counting_since, checks, quotes, settings }) {
    const { admin } = usePage().props;
    return (
        <AdminLayout title="Overview" active="dashboard">
            <div className="report-heading">
                <div>
                    <p className="report-kicker">Admin</p>
                    <h1>Overview</h1>
                    <p>Public checks and quote requests. Days and weeks run on East Africa Time.</p>
                </div>
                <span className="report-status flex items-center gap-1.5">{settings.paused ? <><PauseCircle size={14} aria-hidden /> New checks paused</> : <><PlayCircle size={14} aria-hidden /> Open for checks</>}</span>
            </div>

            <div className="overview-stats admin-stats">
                <Stat label="Checks today" value={stats.today} />
                <Stat label="Checks this week" value={stats.week} note={counting_since ? `Counted since ${shortDate(counting_since)}` : 'Counting starts with the next check'} />
                <Stat label="Running now" value={stats.running} />
                <Stat label="Failed this week" value={stats.failed_week} />
            </div>

            <div className="overview-layout admin-overview">
                <div className="overview-main">
                    <Panel title="Latest checks" note={`${num(stats.kept)} kept now. Each is deleted ${settings.keep_hours > 0 ? `${settings.keep_hours} hours` : 'never'} after it ends.`} href={admin.checks} linkLabel="All checks">
                        <CheckTable checks={checks} compact />
                    </Panel>
                </div>
                <div className="overview-aside">
                    <Panel title="Quote requests" note={`${num(stats.quotes_week)} this week${stats.quotes_failed ? `, ${num(stats.quotes_failed)} e-mails failed` : ''}`} href={admin.quotes} linkLabel="All">
                        {quotes.length === 0 ? <p className="overview-empty pt-4">No quote requests yet.</p> : (
                            <ol>
                                {quotes.map((q) => (
                                    <li key={q.id}>
                                        <div>
                                            <strong className="truncate">{q.name}{q.host && <> · <span className="font-mono">{q.host}</span></>}</strong>
                                            <small>{ago(q.created_at)} · {q.source === 'whatsapp' ? q.summary : `${num(q.issue_count)} issues`}</small>
                                        </div>
                                        <DeliveryStatus delivery={q.delivery} />
                                    </li>
                                ))}
                            </ol>
                        )}
                    </Panel>
                    <Panel title="Public check settings" href={admin.settings} linkLabel="Change">
                        <dl className="grid grid-cols-[1fr_auto] gap-x-4 gap-y-2 p-[18px] text-sm">
                            <dt className="text-muted-foreground">New checks</dt><dd>{settings.paused ? <Badge variant="high">Paused</Badge> : <Badge variant="ok">Open</Badge>}</dd>
                            <dt className="text-muted-foreground">Default page limit</dt><dd className="tabular-nums">{num(settings.default_page_limit)}</dd>
                            <dt className="text-muted-foreground">Maximum page limit</dt><dd className="tabular-nums">{num(settings.max_page_limit)}</dd>
                            <dt className="text-muted-foreground">Kept for</dt><dd>{settings.keep_hours > 0 ? `${num(settings.keep_hours)} hours` : 'Not deleted'}</dd>
                        </dl>
                    </Panel>
                </div>
            </div>
        </AdminLayout>
    );
}

