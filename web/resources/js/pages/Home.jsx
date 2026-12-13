import { Link, useForm, usePage } from '@inertiajs/react';
import { ArrowRight, Check, ChevronRight, Globe2, Loader2 } from 'lucide-react';
import Layout from '@/components/Layout';
import { Badge } from '@/components/ui/badge';
import { ago, num } from '@/lib/format';

export function ResultTag({ status, verdict }) {
    if (status === 'running') return <Badge variant="default">Checking now…</Badge>;
    if (status === 'failed') return <Badge variant="high">Could not finish</Badge>;
    if (status === 'cancelled') return <Badge variant="default">Stopped</Badge>;
    const v = ['Healthy', 'Healthy, with small fixes'].includes(verdict) ? 'ok' : verdict === 'Mostly healthy' ? 'medium' : verdict ? 'high' : 'default';
    return <Badge variant={v}>{verdict ?? 'Done'}</Badge>;
}

export default function Home({ recent, limits }) {
    const { app } = usePage().props;
    const form = useForm({ url: '', max_pages: limits[0], render_javascript: false });
    const submit = (e) => { e.preventDefault(); form.post(app.start); };

    return (
        <Layout title="Check a website" home>
            <div className="home-dashboard">
                <section className="home-welcome">
                    <span className="home-eyebrow"><span /> Your website, made clearer</span>
                    <h1>Make your website easier to find.</h1>
                    <p>Discover technical issues and get a clear plan for what to fix first.</p>
                    <form onSubmit={submit} className="scan-form" noValidate>
                        <label htmlFor="url">Website address</label>
                        <div className="scan-input-row">
                            <div className="scan-input-wrap"><Globe2 aria-hidden size={20} /><input id="url" type="text" inputMode="url" autoComplete="url" autoCapitalize="off" spellCheck={false} placeholder="yourwebsite.com" value={form.data.url} onChange={(e) => form.setData('url', e.target.value)} aria-invalid={form.errors.url ? true : undefined} aria-describedby={form.errors.url ? 'url-error' : undefined} required /></div>
                            <button type="submit" disabled={form.processing}>{form.processing ? <><Loader2 className="animate-spin" size={18} /> Looking up…</> : <>Start check <ArrowRight size={18} /></>}</button>
                        </div>
                        {form.errors.url && <p id="url-error" role="alert" className="scan-error">{form.errors.url}</p>}
                        <label className="render-option" htmlFor="render_javascript"><input id="render_javascript" type="checkbox" checked={form.data.render_javascript} onChange={(e) => form.setData('render_javascript', e.target.checked)} /> Compare JavaScript on up to 20 pages (slower)</label>
                        <div className="scan-form-bottom"><span><Check size={15} /> Checks public pages gently</span><label htmlFor="max_pages">Page limit <select id="max_pages" value={form.data.max_pages} onChange={(e) => form.setData('max_pages', Number(e.target.value))}>{limits.map((n) => <option key={n} value={n}>{num(n)} pages</option>)}</select></label></div>
                    </form>
                </section>
                <section className="recent-section" id="recent" aria-labelledby="recent-title">
                    <div className="recent-heading"><div><h2 id="recent-title">Recent checks</h2><p>Your reports are ready when you need them.</p></div></div>
                    {recent.length > 0 ? <div className="recent-list">{recent.map((scan) => <Link href={scan.url} className="recent-row" key={scan.id}><span className="recent-site-icon"><Globe2 size={19} /></span><span className="recent-site"><strong>{scan.host}</strong><small>{ago(scan.created_at)} · {num(scan.pages_checked)} pages checked</small></span><ResultTag status={scan.status} verdict={scan.verdict} /><ChevronRight className="recent-chevron" size={18} /></Link>)}</div> : <div className="recent-empty">Your checks will appear here after you start one.</div>}
                </section>
            </div>
        </Layout>
    );
}
