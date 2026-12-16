import { Head, Link, usePage } from '@inertiajs/react';
import { Home, Menu, Moon, PanelLeftClose, PanelLeftOpen, Plus, Sun, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import BrandMark from '@/components/BrandMark';
import WhatsAppFloat from '@/components/WhatsAppFloat';

// `nav` replaces the public menu (the admin area passes its own); it gets
// close() for the phone menu and tip() for the folded rail's tooltips.
export default function Layout({ title, actions, children, home = false, reportNav = [], activeSection, onSectionChange, nav, brandHref, brandNote = 'by Pastory Joseph' }) {
    const { app } = usePage().props;
    const [theme, setTheme] = useState(() => document.documentElement.dataset.theme || 'light');
    const [menuOpen, setMenuOpen] = useState(false);
    // Desktop: the side menu folds into an icon rail; the choice is kept in this browser.
    const [collapsed, setCollapsed] = useState(() => document.documentElement.dataset.sidebar === 'collapsed');
    const toggleSidebar = () => {
        const next = !collapsed;
        if (next) document.documentElement.dataset.sidebar = 'collapsed';
        else delete document.documentElement.dataset.sidebar;
        try { localStorage.setItem('seo-check-sidebar', next ? 'collapsed' : 'open'); } catch { /* Still works for this visit. */ }
        setCollapsed(next);
    };
    const tip = (label) => (collapsed ? label : undefined);
    const menuButton = useRef(null);
    const closeButton = useRef(null);
    const toggleTheme = () => {
        const next = theme === 'dark' ? 'light' : 'dark';
        document.documentElement.dataset.theme = next;
        try { localStorage.setItem('seo-check-theme', next); } catch { /* Theme still works for this visit. */ }
        setTheme(next);
    };
    useEffect(() => {
        if (!menuOpen) return;
        closeButton.current?.focus();
        return () => menuButton.current?.focus();
    }, [menuOpen]);
    useEffect(() => {
        const close = (event) => { if (event.key === 'Escape') setMenuOpen(false); };
        window.addEventListener('keydown', close);
        return () => window.removeEventListener('keydown', close);
    }, []);

    return (
        <>
            <Head title={title} />
            <div className="app-shell">
                {menuOpen && <button className="sidebar-backdrop no-print" onClick={() => setMenuOpen(false)} aria-label="Close menu" />}
                <aside id="app-navigation" className={`app-sidebar no-print ${menuOpen ? 'is-open' : ''}`}>
                    <Link href={brandHref ?? app?.home ?? '/'} className="site-brand sidebar-brand" onClick={() => setMenuOpen(false)} title={tip('SEO Check home')}>
                        <span className="site-brand-mark"><BrandMark className="brand-mark-icon" /></span>
                        <span><strong>SEO Check<span className="brand-period">.</span></strong><small>{brandNote}</small></span>
                    </Link>
                    <button ref={closeButton} className="sidebar-close" onClick={() => setMenuOpen(false)} aria-label="Close menu"><X size={20} /></button>
                    <nav className="sidebar-nav" aria-label="Main navigation">
                        {nav ? nav({ close: () => setMenuOpen(false), tip }) : <>
                        <Link href={app?.home ?? '/'} className={`sidebar-item ${home ? 'is-active' : ''}`} onClick={() => setMenuOpen(false)} title={tip('New check')}><Home size={18} /> <span>New check</span></Link>
                        {reportNav.length > 0 && <>
                            <p className="sidebar-label">This report</p>
                            {reportNav.map(({ key, label, icon: Icon }) => <button key={key} type="button" className={`sidebar-item ${activeSection === key ? 'is-active' : ''}`} aria-current={activeSection === key ? 'page' : undefined} title={tip(label)} onClick={() => { onSectionChange(key); setMenuOpen(false); }}><Icon size={18} /><span>{label}</span></button>)}
                        </>}
                        <a className="sidebar-item" href={home ? '#recent' : `${app?.home ?? '/'}#recent`} onClick={() => setMenuOpen(false)} title={tip('Recent checks')}><Plus size={18} /><span>Recent checks</span></a>
                        </>}
                    </nav>
                    <div className="sidebar-bottom"><a href="https://pastatrade101.com">pastatrade101.com</a><span>Made for better websites</span></div>
                </aside>
                <div className="app-body" inert={menuOpen ? true : undefined}>
                    <header className="app-topbar no-print">
                        <button ref={menuButton} className="menu-toggle" type="button" onClick={() => setMenuOpen(true)} aria-label="Open menu" aria-expanded={menuOpen} aria-controls="app-navigation"><Menu size={21} /></button>
                        <button className="sidebar-toggle" type="button" onClick={toggleSidebar} aria-label={collapsed ? 'Expand side menu' : 'Collapse side menu'} title={collapsed ? 'Expand side menu' : 'Collapse side menu'} aria-expanded={!collapsed} aria-controls="app-navigation">{collapsed ? <PanelLeftOpen size={19} aria-hidden /> : <PanelLeftClose size={19} aria-hidden />}</button>
                        <span className="topbar-title">{home ? 'Website check' : title}</span>
                        <div className="topbar-actions">{actions}</div>
                        <button className="theme-toggle" type="button" onClick={toggleTheme} aria-label={theme === 'dark' ? 'Switch to light mode' : 'Switch to dark mode'} title={theme === 'dark' ? 'Switch to light mode' : 'Switch to dark mode'}>{theme === 'dark' ? <Sun size={18} aria-hidden /> : <Moon size={18} aria-hidden />}</button>
                    </header>
                    <main className={home ? 'site-main home-main' : 'site-main'}>{children}</main>
                    <footer className="site-footer"><span>SEO Check <span className="brand-period">.</span> <span className="footer-muted">A clearer path to a better website.</span></span><span>Technical insights, not ranking guarantees. <a href="https://pastatrade101.com">pastatrade101.com</a></span></footer>
                    {/* Public pages only: the admin area passes its own menu. Inside app-body, so the phone menu makes it inert too. */}
                    {!nav && <WhatsAppFloat />}
                </div>
            </div>
        </>
    );
}
