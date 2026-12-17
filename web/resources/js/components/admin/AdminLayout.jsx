import { Head, Link, router, usePage } from '@inertiajs/react';
import { Activity, BadgeDollarSign, Building2, CalendarClock, ExternalLink, FileText, Images, Inbox, LayoutDashboard, ListChecks, LogOut, Mail, MessageCircle, Server, Settings, Siren, Star } from 'lucide-react';
import Layout from '@/components/Layout';

// The private admin area: the app's own shell with an admin menu: the
// public check, then the Client Site Monitor.
const ITEMS = [
    { key: 'dashboard', label: 'Overview', icon: LayoutDashboard },
    { key: 'checks', label: 'Checks', icon: ListChecks },
    { key: 'quotes', label: 'Quote requests', icon: Inbox },
    { key: 'settings', label: 'Settings', icon: Settings },
];
const MAIL = [
    { key: 'mail', label: 'Inbox', icon: Mail, badge: 'mail_unread' },
    { key: 'mailboxes', label: 'Mailboxes', icon: Server },
];
const WHATSAPP = [
    { key: 'whatsapp', label: 'Assistant', icon: MessageCircle },
    { key: 'work', label: 'Our work', icon: Images },
];
const PORTFOLIO = [
    { key: 'reviews', label: 'Reviews', icon: Star, badge: 'reviews_waiting', badgeWord: 'waiting' },
];
const MONITOR = [
    { key: 'sites', label: 'Status board', icon: Activity },
    { key: 'incidents', label: 'Incidents', icon: Siren },
    { key: 'renewals', label: 'Renewals', icon: CalendarClock },
    { key: 'reports', label: 'Monthly reports', icon: FileText },
    { key: 'clients', label: 'Clients', icon: Building2 },
    { key: 'plans', label: 'Plans', icon: BadgeDollarSign },
];

export default function AdminLayout({ title, active, actions, children }) {
    const { admin, app, flash, errors } = usePage().props;
    const nav = ({ close, tip }) => {
        const link = ({ key, label, icon: Icon, badge, badgeWord = 'unread' }) => {
            const count = badge ? admin[badge] : 0;
            return (
                <Link key={key} href={admin[key]} className={`sidebar-item ${active === key ? 'is-active' : ''}`} aria-current={active === key ? 'page' : undefined} onClick={close} title={tip(count ? `${label} (${count} ${badgeWord})` : label)}>
                    <Icon size={18} /><span className="flex-1">{label}</span>
                    {count > 0 && <span className="ml-auto rounded-full bg-primary px-1.5 py-0.5 text-[11px] leading-none font-semibold text-primary-foreground tabular-nums" aria-label={`${count} ${badgeWord}`}>{count > 99 ? '99+' : count}</span>}
                </Link>
            );
        };
        return (
        <>
            <p className="sidebar-label">Mail</p>
            {MAIL.map(link)}
            <p className="sidebar-label">WhatsApp</p>
            {WHATSAPP.map(link)}
            <p className="sidebar-label">Client sites</p>
            {MONITOR.map(link)}
            <p className="sidebar-label">Portfolio</p>
            {PORTFOLIO.map(link)}
            <p className="sidebar-label">Public check</p>
            {ITEMS.map(link)}
            <p className="sidebar-label">Site</p>
            <a className="sidebar-item" href={app.home} target="_blank" rel="noreferrer" title={tip('Open SEO Check')}><ExternalLink size={18} /><span>Open SEO Check</span></a>
            <p className="sidebar-label">Signed in</p>
            <button type="button" className="sidebar-item" onClick={() => { close(); router.post(admin.logout); }} title={tip(`Sign out ${admin.email}`)}>
                <LogOut size={18} /><span className="min-w-0"><span className="block">Sign out</span><small className="block truncate text-xs">{admin.email}</small></span>
            </button>
        </>
        );
    };

    return (
        <Layout title={title} nav={nav} brandHref={admin.dashboard} brandNote="Admin" actions={actions}>
            <Head><meta name="robots" content="noindex, nofollow" /></Head>
            {flash?.notice && <div role="status" className="report-notice border-primary/30 bg-accent text-accent-foreground">{flash.notice}</div>}
            {(errors?.check || errors?.site || errors?.renewal || errors?.report || errors?.mail) && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">{errors.check || errors.site || errors.renewal || errors.report || errors.mail}</div>}
            {children}
        </Layout>
    );
}
