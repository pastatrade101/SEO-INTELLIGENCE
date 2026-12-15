import { Link, useForm, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';
import { ArrowRight, Check, ChevronRight, Globe2, Loader2 } from 'lucide-react';
import Layout from '@/components/Layout';
import { HealthTag } from '@/components/report/HealthScore';
import { Badge } from '@/components/ui/badge';
import { ago, num } from '@/lib/format';
import { forgetCheck, forgetChecks, loadRecent } from '@/lib/recentChecks';

export function ResultTag({ status, verdict }) {
    if (status === 'running') return <Badge variant="default">Checking now…</Badge>;
    if (status === 'failed') return <Badge variant="high">Could not finish</Badge>;
    if (status === 'cancelled') return <Badge variant="default">Stopped</Badge>;
    const v = ['Healthy', 'Healthy, with small fixes'].includes(verdict) ? 'ok' : verdict === 'Mostly healthy' ? 'medium' : verdict ? 'high' : 'default';
    return <Badge variant={v}>{verdict ?? 'Done'}</Badge>;
}

export default function Home({ limits, intents = [], paused = null }) {
    const { app, flash } = usePage().props;
    const keep = app.keep_hours > 0 ? `${app.keep_hours} hours` : null;
    // Kept in this browser only; the server stores no list of checks.
    const [recent, setRecent] = useState([]);
    useEffect(() => {
        // An old report link brought the visitor here: that check is gone.
        if (typeof flash?.expired === 'string') forgetCheck(flash.expired);
        setRecent(loadRecent(app.keep_hours));
    }, [flash?.expired]);
    const clear = () => { forgetChecks(); setRecent([]); };
    const form = useForm({ url: '', max_pages: limits[0], render_javascript: false, intent: '' });
    const submit = (e) => {
        e.preventDefault();
        // Asked before the check starts, so the answer is never lost to a busy engine.
        if (intents.length > 0 && !form.data.intent) {
            form.setError('intent', 'Choose what brings you here.');
            document.querySelector('input[name="intent"]')?.focus();
            return;
        }
        form.post(app.start);
    };

    return (
        <Layout title="Check a website" home>
            <div className="home-dashboard">
                <section className="home-welcome">
                    {paused && <div role="status" className="report-notice home-expired">{paused}</div>}
                    {flash?.expired && <div role="status" className="report-notice home-expired">That report has been deleted. We delete every report {keep ?? 'a while'} after the check finishes. Start a new check for fresh results.</div>}
                    <span className="home-eyebrow"><span /> Your website, made clearer</span>
                    <h1>Make your website easier to find.</h1>
                    <p>Discover technical issues and get a clear plan for what to fix first.</p>
                    <form onSubmit={submit} className="scan-form" noValidate>
                        <label htmlFor="url">Website address</label>
                        <div className="scan-input-row">
                            <div className="scan-input-wrap"><Globe2 aria-hidden size={20} /><input id="url" type="text" inputMode="url" autoComplete="url" autoCapitalize="off" spellCheck={false} placeholder="yourwebsite.com" value={form.data.url} onChange={(e) => form.setData('url', e.target.value)} aria-invalid={form.errors.url ? true : undefined} aria-describedby={form.errors.url ? 'url-error' : undefined} required /></div>
                            <button type="submit" disabled={form.processing || paused !== null}>{form.processing ? <><Loader2 className="animate-spin" size={18} /> Looking up…</> : <>Start check <ArrowRight size={18} /></>}</button>
                        </div>
                        {form.errors.url && <p id="url-error" role="alert" className="scan-error">{form.errors.url}</p>}
                        {intents.length > 0 && (
                            <fieldset className="intent-group" aria-describedby={form.errors.intent ? 'intent-error' : 'intent-note'}>
                                <legend>What brings you here?</legend>
                                <div className="intent-options">
                                    {intents.map((i) => (
                                        <label key={i.key} className="intent-option">
                                            <input type="radio" name="intent" value={i.key} checked={form.data.intent === i.key} onChange={() => { form.setData('intent', i.key); form.clearErrors('intent'); }} />
                                            <span>{form.data.intent === i.key && <Check aria-hidden size={14} />}{i.label}</span>
                                        </label>
                                    ))}
                                </div>
                                {form.errors.intent
                                    ? <p id="intent-error" role="alert" className="scan-error">{form.errors.intent}</p>
                                    : <p id="intent-note" className="intent-note">We keep the site address and this answer. The report itself is still deleted{keep ? ` after ${keep}` : ''}.</p>}
                            </fieldset>
                        )}
                        <label className="render-option" htmlFor="render_javascript"><input id="render_javascript" type="checkbox" checked={form.data.render_javascript} onChange={(e) => form.setData('render_javascript', e.target.checked)} /> Compare JavaScript on up to 20 pages (slower)</label>
                        <div className="scan-form-bottom"><div className="scan-promises"><span><Check size={15} /> Checks public pages gently</span>{keep && <span><Check size={15} /> Report deleted after {keep}</span>}</div><label htmlFor="max_pages">Page limit <select id="max_pages" value={form.data.max_pages} onChange={(e) => form.setData('max_pages', Number(e.target.value))}>{limits.map((n) => <option key={n} value={n}>{num(n)} pages</option>)}</select></label></div>
                    </form>
                </section>
                <section className="recent-section" id="recent" aria-labelledby="recent-title">
                    <div className="recent-heading"><div><h2 id="recent-title">Your recent checks</h2><p>Saved only in this browser. Nobody else can see this list.</p></div>{recent.length > 0 && <button type="button" className="recent-clear" onClick={clear}>Clear list</button>}</div>
                    {recent.length > 0 ? <div className="recent-list">{recent.map((scan) => <Link href={scan.url} className="recent-row" key={scan.id}><span className="recent-site-icon"><Globe2 size={19} /></span><span className="recent-site"><strong>{scan.host}</strong><small>{ago(scan.created_at)}{scan.pages_checked != null ? ` · ${num(scan.pages_checked)} pages checked` : ''}{scan.crawl_status === 'partial' ? ' · Partial crawl' : ''}</small></span>{scan.status === 'done' && scan.health_score != null ? <HealthTag score={scan.health_score} label={scan.health_label} band={scan.health_band} /> : <ResultTag status={scan.status} verdict={scan.verdict} />}<ChevronRight className="recent-chevron" size={18} /></Link>)}</div> : <div className="recent-empty">Checks you run in this browser will appear here.</div>}
                </section>
            </div>
        </Layout>
    );
}
