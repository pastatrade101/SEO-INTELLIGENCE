import { Head, Link, router, usePage } from '@inertiajs/react';
import { Activity, BadgeDollarSign, Building2, CalendarClock, ExternalLink, FileText, Inbox, LayoutDashboard, ListChecks, LogOut, Settings, Siren } from 'lucide-react';
import Layout from '@/components/Layout';

// The private admin area: the app's own shell with an admin menu: the
// public check, then the Client Site Monitor.
const ITEMS = [
    { key: 'dashboard', label: 'Overview', icon: LayoutDashboard },
    { key: 'checks', label: 'Checks', icon: ListChecks },
    { key: 'quotes', label: 'Quote requests', icon: Inbox },
    { key: 'settings', label: 'Settings', icon: Settings },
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
        const link = ({ key, label, icon: Icon }) => (
            <Link key={key} href={admin[key]} className={`sidebar-item ${active === key ? 'is-active' : ''}`} aria-current={active === key ? 'page' : undefined} onClick={close} title={tip(label)}>
                <Icon size={18} /><span>{label}</span>
            </Link>
        );
        return (
        <>
            <p className="sidebar-label">Client sites</p>
            {MONITOR.map(link)}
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
            {(errors?.check || errors?.site || errors?.renewal || errors?.report) && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">{errors.check || errors.site || errors.renewal || errors.report}</div>}
            {children}
        </Layout>
    );
}
