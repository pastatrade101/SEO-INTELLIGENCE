import { Link, router, usePage } from '@inertiajs/react';
import { Check, Circle, Lightbulb, Loader2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import Layout from '@/components/Layout';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { dateTime, num } from '@/lib/format';
import { rememberCheck } from '@/lib/recentChecks';
import { cn } from '@/lib/utils';

const INSIGHTS = [
    { title: 'Help search engines discover your pages', text: 'Google primarily finds new pages through links. Make sure your important pages are linked from other relevant pages on your site.' },
    { title: 'Make each page easy to understand', text: 'Clear, unique page titles help people understand what a page offers and can influence how it appears in Google Search.' },
    { title: 'Think beyond the technical fixes', text: 'A healthy website is a foundation. Useful, original content that answers your visitors’ questions matters too.' },
    { title: 'Give changes time to work', text: 'Search changes can take time to show an effect. After making improvements, check again and monitor your results over time.' },
];

const COUNTS = [
    ['found', 'Found'],
    ['checked', 'Checked'],
    ['failed', 'No answer'],
    ['skipped', 'Skipped'],
];

function StepMark({ state }) {
    if (state === 'done') {
        return <span className="grid size-5 place-items-center rounded-full bg-primary text-primary-foreground"><Check className="size-3" strokeWidth={3} aria-hidden /></span>;
    }
    if (state === 'current') return <Loader2 className="size-5 animate-spin text-primary" aria-hidden />;
    if (state === 'failed') return <span className="grid size-5 place-items-center rounded-full bg-flag-high text-white text-xs font-bold" aria-hidden>!</span>;
    return <Circle className="size-5 text-input" aria-hidden />;
}

export default function Progress({ scan, steps, poll }) {
    const { app, errors } = usePage().props;
    const [status, setStatus] = useState(null);
    const [stopping, setStopping] = useState(false);
    const [shown, setShown] = useState(0);
    const [lost, setLost] = useState(null);
    const [insightIndex, setInsightIndex] = useState(0);
    const seen = useRef(new Set());
    const timer = useRef(null);

    useEffect(() => {
        rememberCheck({ id: scan.id, host: scan.host, url: scan.links.show, created_at: scan.created_at, status: scan.status });
    }, [scan.id]);
    useEffect(() => {
        if (status?.state && status.state !== 'running') rememberCheck({ id: scan.id, status: status.state });
    }, [scan.id, status?.state]);

    useEffect(() => {
        const interval = setInterval(() => setInsightIndex((index) => (index + 1) % INSIGHTS.length), 9000);
        return () => clearInterval(interval);
    }, []);

    useEffect(() => {
        let failures = 0;
        let alive = true;
        const pollMs = Math.max(800, Number(poll || 1.5) * 1000);

        const tick = async () => {
            try {
                const res = await fetch(scan.links.status, { headers: { Accept: 'application/json' } });
                const s = await res.json();
                if (!res.ok) throw new Error(s.error || `Server answered ${res.status}`);
                if (!alive) return;
                failures = 0;
                setLost(null);
                setStatus(s);
                // The bar never moves backwards, even when more pages turn up.
                setShown((prev) => Math.max(prev, Math.min(100, s.percent ?? 0)));
                if (s.state === 'running' || s.state === 'paused') {
                    timer.current = setTimeout(tick, pollMs);
                } else if (s.state === 'done') {
                    timer.current = setTimeout(() => router.visit(s.results_url), 900);
                }
            } catch (e) {
                if (!alive) return;
                failures += 1;
                setLost(`Lost contact with the checker (${e.message}). Retrying…`);
                timer.current = setTimeout(tick, Math.min(15000, pollMs * 2 ** failures));
            }
        };
        const onVisible = () => {
            if (document.visibilityState === 'visible' && timer.current) {
                clearTimeout(timer.current);
                tick();
            }
        };
        document.addEventListener('visibilitychange', onVisible);
        tick();
        return () => {
            alive = false;
            clearTimeout(timer.current);
            document.removeEventListener('visibilitychange', onVisible);
        };
    }, [scan.links.status, poll]);

    // Stop is final: the page shows the check as stopped at once, without
    // waiting for the next status poll (the server marks it stopped too).
    const stop = () => {
        setStopping(true);
        router.post(scan.links.cancel, {}, {
            preserveScroll: true,
            onSuccess: () => setStatus((prev) => ({ ...(prev ?? {}), state: 'cancelled', headline: 'The check was stopped.', checking_now: [], error: null })),
            onFinish: () => setStopping(false),
        });
    };

    // Until the first status answer arrives nothing is known: the check may
    // just have started or have finished long ago, so show neither 0% nor zeros.
    const loading = status === null;
    const state = status?.state ?? 'running';
    const running = state === 'running' || state === 'paused';
    const stopped = !running && state !== 'done';
    const stepState = Object.fromEntries((status?.steps ?? []).map((s) => [s.key, s]));
    const now = new Set(status?.checking_now ?? []);
    const feed = (status?.recent ?? []).slice(0, 10);

    return (
        <Layout title={`Checking ${scan.host}`}>
            <div className="mb-5">
                <h1 className="text-2xl font-semibold tracking-tight">Checking <span className="font-mono">{scan.host}</span></h1>
                <p className="mt-1 text-sm text-muted-foreground">
                    Up to {num(scan.max_pages)} pages · started {dateTime(scan.created_at)}. You can leave this page; the check keeps running.
                </p>
            </div>

            <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,1fr)_340px]">
                <Card>
                    <CardContent className="p-6">
                        <div className="flex items-baseline justify-between gap-4">
                            <p className="min-w-0 flex-1 font-medium" aria-live="polite">{loading ? 'Getting the latest progress…' : status.headline}</p>
                            {loading
                                ? <span className="h-8 w-14 shrink-0 animate-pulse self-center rounded-md bg-muted" aria-hidden />
                                : <span className="shrink-0 font-mono text-2xl font-semibold tabular-nums">{shown}%</span>}
                        </div>
                        <div
                            className="mt-3 h-2.5 overflow-hidden rounded-full bg-muted"
                            role="progressbar"
                            aria-label="Check progress"
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-valuenow={loading ? undefined : shown}
                            aria-busy={loading || undefined}
                        >
                            <div
                                className={cn('h-full rounded-full transition-[width] duration-700', stopped ? 'bg-flag-high' : 'bg-primary')}
                                style={{ width: `${shown}%` }}
                            />
                        </div>

                        <ol className="mt-6 space-y-3">
                            {steps.map((step, i) => {
                                const s = stepState[step.key];
                                let st = s?.state ?? (i === 0 && !loading ? 'current' : 'todo');
                                if (stopped && st === 'current') st = 'todo';
                                return (
                                    <li key={step.key} className="flex gap-3">
                                        <StepMark state={st} />
                                        <div>
                                            <div className={cn('text-sm', st === 'todo' ? 'text-muted-foreground' : 'font-medium')}>{step.label}</div>
                                            {s?.detail && <div className="text-xs text-muted-foreground">{s.detail}</div>}
                                        </div>
                                    </li>
                                );
                            })}
                        </ol>

                        {errors?.cancel && (
                            <div role="alert" className="mt-6 rounded-md border border-flag-high/30 bg-flag-high-bg p-3 text-sm text-flag-high">
                                The check could not be stopped: {errors.cancel}
                            </div>
                        )}
                        {errors?.again && (
                            <div role="alert" className="mt-6 rounded-md border bg-muted p-3 text-sm">{errors.again}</div>
                        )}
                        {(lost || (stopped && status?.error)) && (
                            <div role="alert" className="mt-6 rounded-md border border-flag-high/30 bg-flag-high-bg p-3 text-sm text-flag-high">
                                {lost ?? status.error}
                            </div>
                        )}

                        <div className="mt-6 flex flex-wrap gap-2 no-print">
                            {running && !loading && (
                                <Button variant="outline" size="sm" onClick={stop} disabled={stopping} aria-busy={stopping}>{stopping ? 'Stopping…' : 'Stop the check'}</Button>
                            )}
                            {stopped && (
                                <>
                                    <Button variant="outline" size="sm" asChild><Link href={app.home}>Check another site</Link></Button>
                                    <Button size="sm" onClick={() => router.post(scan.links.again)}>Try again</Button>
                                </>
                            )}
                            {state === 'done' && <p className="text-sm text-primary">Done. Opening the results…</p>}
                        </div>
                    </CardContent>
                </Card>

                <div className="self-start"><Card>
                    <CardHeader>
                        <CardTitle className="flex items-center gap-2">
                            {running && <span className="size-2 animate-pulse rounded-full bg-primary" aria-hidden />} Live
                        </CardTitle>
                    </CardHeader>
                    <CardContent>
                        <dl className="grid grid-cols-2 gap-3">
                            {COUNTS.map(([k, label]) => (
                                <div key={k} className="rounded-md bg-muted px-3 py-2">
                                    <dt className="text-xs text-muted-foreground">{label}</dt>
                                    <dd className="font-mono text-lg font-semibold tabular-nums">
                                        {loading ? <span className="my-1 block h-5 w-10 animate-pulse rounded bg-background/70" aria-hidden /> : num(status.counts?.[k] ?? 0)}
                                    </dd>
                                </div>
                            ))}
                        </dl>
                        <ul className="mt-4 space-y-1.5 text-[13px]">
                            {feed.length === 0 && <li className="text-muted-foreground">Pages appear here as they are checked.</li>}
                            {feed.map((p) => {
                                const fresh = !seen.current.has(p);
                                seen.current.add(p);
                                return (
                                    <li key={p} title={p} className={cn('truncate font-mono', fresh && 'animate-in fade-in')}>
                                        <span className="text-muted-foreground">{now.has(p) ? 'Checking ' : 'Checked '}</span>{p}
                                    </li>
                                );
                            })}
                        </ul>
                    </CardContent>
                </Card>
                <aside className="progress-insight" aria-label="SEO insight">
                    <h2 className="flex items-center gap-2"><Lightbulb size={17} aria-hidden /> While we check</h2>
                    <p><strong>{INSIGHTS[insightIndex].title}.</strong> {INSIGHTS[insightIndex].text}</p>
                    <a href="https://developers.google.com/search/docs/fundamentals/seo-starter-guide" target="_blank" rel="noreferrer">Learn more from Google Search Central</a>
                </aside></div>
            </div>
        </Layout>
    );
}
