import { router } from '@inertiajs/react';
import { FileText, Mail, MessageCircle, Phone } from 'lucide-react';
import AdminLayout from '@/components/admin/AdminLayout';
import { DeliveryStatus } from '@/components/admin/CheckStatus';
import Pager from '@/components/admin/Pager';
import { Card } from '@/components/ui/card';
import { Select } from '@/components/ui/select';
import { dateTime, num } from '@/lib/format';

const DELIVERY = [['', 'All'], ['sent', 'E-mail sent'], ['failed', 'E-mail failed'], ['not_configured', 'E-mail not set up'], ['whatsapp', 'From WhatsApp']];

export default function Quotes({ quotes, filters, counts }) {
    const all = Object.values(counts).reduce((a, b) => a + b, 0);
    const filter = (delivery) => router.get(window.location.pathname, delivery ? { delivery } : {}, { preserveState: true, preserveScroll: true });

    return (
        <AdminLayout title="Quote requests" active="quotes">
            <div className="report-heading">
                <div>
                    <p className="report-kicker">Admin</p>
                    <h1>Quote requests</h1>
                    <p>People asking for the problems in their report to be fixed, and requests sent through the WhatsApp assistant. Requests are kept even when the e-mail to you failed.</p>
                </div>
                <div>
                    <label htmlFor="delivery" className="text-xs font-medium text-muted-foreground">Show</label>
                    <Select id="delivery" className="mt-1 block h-9" value={filters.delivery} onChange={(e) => filter(e.target.value)}>
                        {DELIVERY.map(([value, label]) => <option key={value} value={value}>{label} ({num(value ? counts[value] ?? 0 : all)})</option>)}
                    </Select>
                </div>
            </div>
            <Card>
                {quotes.rows.length === 0 ? <p className="px-4 py-6 text-sm text-muted-foreground">No quote requests here.</p> : (
                    <ul>
                        {quotes.rows.map((q) => (
                            <li key={q.id} className="grid gap-3 border-b border-hairline px-4 py-4 last:border-0 md:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)_auto]">
                                <div className="min-w-0">
                                    <div className="font-medium">{q.name}</div>
                                    {q.email && <a href={`mailto:${q.email}`} className="mt-1 flex items-center gap-1.5 text-sm text-primary break-all"><Mail size={14} aria-hidden />{q.email}</a>}
                                    {q.chat && <a href={q.chat} target="_blank" rel="noreferrer" className="mt-1 flex items-center gap-1.5 text-sm text-primary"><MessageCircle size={14} aria-hidden />WhatsApp chat</a>}
                                    {q.phone && <a href={`tel:${q.phone.replace(/[^+\d]/g, '')}`} className="mt-1 flex items-center gap-1.5 text-sm text-primary"><Phone size={14} aria-hidden />{q.phone}</a>}
                                    <div className="mt-1 text-xs text-muted-foreground">{dateTime(q.created_at)}</div>
                                </div>
                                <div className="min-w-0 text-sm">
                                    {q.source === 'whatsapp' ? (
                                        <div className="flex flex-wrap items-center gap-2">
                                            <span className="font-medium">{q.summary}</span>
                                            {q.host && <span className="font-mono text-muted-foreground">{q.host}</span>}
                                            {q.report && <a href={q.report} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 text-xs text-primary"><FileText size={13} aria-hidden />Free check</a>}
                                            {q.lead && <a href={q.lead} className="inline-flex items-center gap-1 text-xs text-primary"><MessageCircle size={13} aria-hidden />Chat details</a>}
                                        </div>
                                    ) : (
                                        <>
                                            <div className="flex flex-wrap items-center gap-2"><span className="font-mono font-medium">{q.host}</span>{q.report ? <a href={q.report} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 text-xs text-primary"><FileText size={13} aria-hidden />Report</a> : <span className="text-xs text-muted-foreground">Report deleted</span>}</div>
                                            <div className="mt-1 text-muted-foreground">{num(q.issue_count)} issues{q.issues.length > 0 && `: ${q.issues.join('; ')}${q.issue_count > q.issues.length ? '…' : ''}`}</div>
                                        </>
                                    )}
                                    {q.message && <p className="mt-2 whitespace-pre-line rounded-md bg-muted px-3 py-2">{q.message}</p>}
                                </div>
                                <div className="md:text-right">
                                    <DeliveryStatus delivery={q.delivery} />
                                    {q.delivery_error && <div className="mt-1 max-w-56 text-xs text-flag-high">{q.delivery_error}</div>}
                                </div>
                            </li>
                        ))}
                    </ul>
                )}
                <Pager page={quotes} noun="requests" />
            </Card>
        </AdminLayout>
    );
}
