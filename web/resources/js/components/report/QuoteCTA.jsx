import { useForm, usePage } from '@inertiajs/react';
import { Check, CheckCircle2, Loader2, Lock, MessageCircle, Send } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { SeverityBadge } from '@/components/Severity';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { num, plural } from '@/lib/format';
import { gain, quoteMessage, whatsappHref } from '@/lib/quote';
import { cn } from '@/lib/utils';

export function scrollToQuote() {
    const el = document.getElementById('quote');
    if (!el) return;
    el.scrollIntoView({ behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth', block: 'start' });
    setTimeout(() => document.getElementById('quote-name')?.focus({ preventScroll: true }), 400);
}

/** The urgency line, built only from what the check actually found. */
function urgency(summary) {
    const o = summary.open_findings;
    const serious = o.critical + o.high;
    const parts = [];
    if (summary.pages_with_serious_issues > 0) {
        parts.push(`${num(summary.pages_with_serious_issues)} of your ${plural(summary.pages_checked, 'page', 'pages')} have a serious issue to review.`);
    } else if (serious === 0 && o.medium + o.low > 0) {
        parts.push(`${plural(o.medium + o.low, 'smaller issue is', 'smaller issues are')} holding your pages back.`);
    }
    const c = summary.changes_since_previous_crawl;
    const worse = c.opened + c.regressed;
    if (worse > 0) parts.push(`${plural(worse, 'problem', 'problems')} appeared since the previous check.`);
    return parts.join(' ');
}

/**
 * The quote offer on the results page: the problems found, what fixing each
 * gives the site, and a short form that e-mails the request (via Resend).
 */
export default function QuoteCTA({ scan, host, verdict, summary, items, preselect }) {
    const { contact, quote, flash, app } = usePage().props;
    const top = useMemo(() => items.slice(0, 6), [items]);
    const [picked, setPicked] = useState(() => new Set(top.map((i) => i.rule_id)));
    const [note, setNote] = useState(false);
    // The issue list is open beside the form on wide screens and folded above
    // it on phones. Folded, the form takes the full width (no empty column).
    const [issuesOpen, setIssuesOpen] = useState(false);
    useEffect(() => {
        if (window.matchMedia('(min-width: 1024px)').matches) setIssuesOpen(true);
    }, []);
    const sent = flash?.quote_sent;

    // "Get a quote for this fix" in the fix list narrows the form to one issue.
    useEffect(() => {
        setPicked(new Set(preselect?.ruleId ? [preselect.ruleId] : top.map((item) => item.rule_id)));
    }, [preselect, top]);

    const form = useForm({ name: '', email: '', phone: '', message: '', company_site: '' });
    const chosen = items.filter((i) => picked.has(i.rule_id));
    const displayed = [...top, ...chosen.filter((item) => !top.some((entry) => entry.rule_id === item.rule_id))];

    const submit = (e) => {
        e.preventDefault();
        form.transform((d) => ({
            ...d,
            issues: chosen.map((i) => ({ rule_id: i.rule_id, title: i.title, affected: i.affected })),
            context: { verdict: verdict.word, serious_pages: summary.pages_with_serious_issues, pages_checked: summary.pages_checked },
        }));
        form.post(scan.links.quote, { preserveScroll: true, onSuccess: () => form.reset() });
    };

    const wa = whatsappHref(contact?.whatsapp, quoteMessage({ host, verdict: verdict.word, items: chosen.length ? chosen : top, reportUrl: scan.links.results }));
    const who = contact?.name || 'an expert';
    const line = urgency(summary);

    if (sent) {
        return (
            <section id="quote" aria-live="polite" className="scroll-mt-4 rounded-lg border-2 border-primary bg-accent p-6 text-accent-foreground">
                <div className="flex gap-3">
                    <CheckCircle2 className="size-8 shrink-0 text-primary" aria-hidden />
                    <div>
                        <h2 className="text-xl font-semibold">Thanks, {sent.name}. Your request is in.</h2>
                        <p className="mt-1 text-sm">
                            {contact?.name ? `${contact.name} will reply` : 'You will get a reply'} with a quote for {host}
                            {quote?.reply_time ? ` ${quote.reply_time}` : ''} at {sent.email}.
                        </p>
                        <ul className="mt-3 space-y-1 text-sm">
                            <li className="flex gap-2"><Check className="mt-0.5 size-4 text-primary" aria-hidden /> Your report is attached to the request, so there's nothing to explain.</li>
                            <li className="flex gap-2"><Check className="mt-0.5 size-4 text-primary" aria-hidden /> The quote is free and you decide whether to go ahead.</li>
                        </ul>
                        {wa && (
                            <Button asChild className="mt-4 bg-[#1a7f4b] hover:bg-[#156b3f]">
                                <a href={wa} target="_blank" rel="noopener noreferrer"><MessageCircle aria-hidden /> Want it faster? Chat on WhatsApp</a>
                            </Button>
                        )}
                    </div>
                </div>
            </section>
        );
    }

    return (
        <section id="quote" aria-labelledby="quote-title" className="scroll-mt-4 overflow-hidden rounded-lg border-2 border-primary bg-card">
            <div className="bg-primary px-5 py-4 text-primary-foreground">
                <p className="label-caps opacity-80">Free quote · No obligation</p>
                <h2 id="quote-title" className="mt-1 text-xl font-semibold tracking-tight sm:text-2xl">
                    {items.length > 0 ? 'Get help improving your website' : 'Keep your website healthy'}
                    <span className="quote-host">{host}</span>
                </h2>
                {line && <p className="mt-1 text-sm opacity-90">{line}</p>}
            </div>

            <div className={cn('quote-content grid grid-cols-1 gap-6 p-5', issuesOpen && 'lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]')}>
                <details className="quote-issues lg:order-first" open={issuesOpen} onToggle={(e) => setIssuesOpen(e.currentTarget.open)}>
                    <summary className="cursor-pointer text-sm font-semibold text-primary">Choose issues for your quote <span className="text-muted-foreground font-normal">({chosen.length} selected)</span></summary>
                    <fieldset className="mt-3">
                    <legend className="sr-only">What you want fixed</legend>
                    {top.length === 0 ? (
                        <p className="mt-2 text-sm text-muted-foreground">No problems were found. Ask {who} about keeping it that way as the site grows.</p>
                    ) : (
                        <ul className="mt-2 space-y-2">
                            {displayed.map((it) => {
                                const on = picked.has(it.rule_id);
                                const g = gain(it.category);
                                return (
                                    <li key={it.rule_id}>
                                        <label className={cn('flex cursor-pointer gap-3 rounded-md border p-3 transition-colors', on ? 'border-primary bg-accent/60' : 'border-border hover:bg-muted')}>
                                            <input
                                                type="checkbox"
                                                className="mt-1 size-4 accent-[#0f5f58]"
                                                checked={on}
                                                onChange={() => setPicked((s) => {
                                                    const n = new Set(s);
                                                    n.has(it.rule_id) ? n.delete(it.rule_id) : n.add(it.rule_id);
                                                    return n;
                                                })}
                                            />
                                            <span className="min-w-0 flex-1">
                                                <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
                                                    {it.title} <SeverityBadge severity={it.severity} />
                                                </span>
                                                <span className="mt-0.5 block text-xs text-muted-foreground">{plural(it.affected, 'page', 'pages')} affected</span>
                                                <span className="mt-1 flex gap-1.5 text-sm text-primary"><Check className="mt-0.5 size-4 shrink-0" aria-hidden />{g.short}</span>
                                            </span>
                                        </label>
                                    </li>
                                );
                            })}
                        </ul>
                    )}
                    {items.length > displayed.length && (
                        <p className="mt-2 text-xs text-muted-foreground">The other {items.length - displayed.length} are in the report the quote will look at.</p>
                    )}
                    </fieldset>
                </details>

                <form onSubmit={submit} noValidate className="order-first space-y-3 lg:order-none">
                    <p className="text-sm">Ask {who} for a quote. Your report goes with the request, so you don't need to explain anything.</p>
                    {chosen.length > 0 && <p className="text-xs text-muted-foreground">{chosen.length} {chosen.length === 1 ? 'issue' : 'issues'} selected for your quote. You can change your selection in the issue list.</p>}
                    <div>
                        <label htmlFor="quote-name" className="text-sm font-medium">Your name</label>
                        <Input id="quote-name" autoComplete="name" value={form.data.name} onChange={(e) => form.setData('name', e.target.value)}
                            aria-invalid={form.errors.name ? true : undefined} required className="mt-1 h-10" />
                        {form.errors.name && <p role="alert" className="mt-1 text-xs text-destructive">{form.errors.name}</p>}
                    </div>
                    <div>
                        <label htmlFor="quote-email" className="text-sm font-medium">E-mail for the quote</label>
                        <Input id="quote-email" type="email" autoComplete="email" inputMode="email" value={form.data.email} onChange={(e) => form.setData('email', e.target.value)}
                            aria-invalid={form.errors.email ? true : undefined} required className="mt-1 h-10" />
                        {form.errors.email && <p role="alert" className="mt-1 text-xs text-destructive">{form.errors.email}</p>}
                    </div>
                    <div>
                        <label htmlFor="quote-phone" className="text-sm font-medium">Phone or WhatsApp <span className="font-normal text-muted-foreground">(optional)</span></label>
                        <Input id="quote-phone" type="tel" autoComplete="tel" inputMode="tel" placeholder="+255 7XX XXX XXX" value={form.data.phone} onChange={(e) => form.setData('phone', e.target.value)}
                            aria-invalid={form.errors.phone ? true : undefined} className="mt-1 h-10" />
                        {form.errors.phone && <p role="alert" className="mt-1 text-xs text-destructive">{form.errors.phone}</p>}
                    </div>
                    {note ? (
                        <div>
                            <label htmlFor="quote-message" className="text-sm font-medium">Anything to add? <span className="font-normal text-muted-foreground">(optional)</span></label>
                            <Textarea id="quote-message" value={form.data.message} onChange={(e) => form.setData('message', e.target.value)} maxLength={2000} className="mt-1" />
                        </div>
                    ) : (
                        <button type="button" onClick={() => setNote(true)} className="text-sm text-primary hover:underline">+ Add a note</button>
                    )}
                    {/* Honeypot for bots; hidden from people and screen readers. Its label
                        and name match nothing a browser or password manager fills in, so
                        autofill leaves it empty (an autofilled "Company site" turned real
                        people away on 15 Dec 2026). */}
                    <div aria-hidden="true" className="absolute -left-[9999px] size-px overflow-hidden">
                        <label htmlFor="quote-trap">Leave this empty</label>
                        <input id="quote-trap" name="quote_trap" type="text" tabIndex={-1} autoComplete="off" data-1p-ignore="true" data-lpignore="true" data-bwignore="true" data-form-type="other"
                            value={form.data.company_site} onChange={(e) => form.setData('company_site', e.target.value)} />
                    </div>
                    {(form.errors.company_site || form.errors.issues) && <p role="alert" className="text-xs text-destructive">{form.errors.company_site || form.errors.issues}</p>}
                    <Button type="submit" size="lg" className="w-full text-base" disabled={form.processing}>
                        {form.processing ? <><Loader2 className="animate-spin" aria-hidden /> Sending…</> : <><Send aria-hidden /> Get my free quote</>}
                    </Button>
                    {wa && (
                        <Button asChild variant="outline" className="w-full">
                            <a href={wa} target="_blank" rel="noopener noreferrer"><MessageCircle aria-hidden /> Or chat on WhatsApp</a>
                        </Button>
                    )}
                    <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
                        <Lock className="size-3.5" aria-hidden /> Free and with no obligation. Your details are used only to reply to you.
                    </p>
                    {app?.debug && !quote?.email_ready && (
                        <p className="rounded-md border border-dashed border-input p-2 text-xs text-muted-foreground">
                            Owner note (shown in debug mode only): requests are saved in the database but not e-mailed until RESEND_API_KEY, SEO_QUOTE_FROM and SEO_CONTACT_EMAIL are set.
                        </p>
                    )}
                </form>
            </div>
            <p className="hidden border-t border-hairline px-5 py-2 text-sm print:block">
                To get these fixed, contact {contact?.name ? `${contact.name}: ` : ''}
                {[contact?.email, contact?.whatsapp && `WhatsApp +${contact.whatsapp}`].filter(Boolean).join(' · ')}
            </p>
        </section>
    );
}

/** A slim bar on phones that brings the quote form back into view. */
export function QuoteBar({ count }) {
    const { flash } = usePage().props;
    const [show, setShow] = useState(false);
    useEffect(() => {
        const el = document.getElementById('quote');
        if (!el) return undefined;
        const io = new IntersectionObserver(([e]) => setShow(!e.isIntersecting && window.scrollY > 300), { threshold: 0 });
        io.observe(el);
        const onScroll = () => setShow((s) => s && window.scrollY > 300);
        window.addEventListener('scroll', onScroll, { passive: true });
        return () => { io.disconnect(); window.removeEventListener('scroll', onScroll); };
    }, []);
    if (!show || flash?.quote_sent) return null;
    return (
        <div className="fixed inset-x-0 bottom-0 z-40 border-t border-border bg-card/95 p-3 shadow-lg backdrop-blur no-print lg:hidden">
            <Button className="w-full" size="lg" onClick={scrollToQuote}>
                <Send aria-hidden /> {count > 0 ? `Get ${count === 1 ? 'it' : `all ${count}`} fixed: free quote` : 'Get a free quote'}
            </Button>
        </div>
    );
}
