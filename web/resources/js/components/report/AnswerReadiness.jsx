import SafeLink from '@/components/SafeLink';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { dateTime, num, safeHref } from '@/lib/format';

// AI Answer Readiness: a separate analysis with its own checks and counts.
// It has no score and never changes the SEO findings or the health score.

const STATUS = {
    passed: ['Passed', 'ok'],
    needs_review: ['Needs review', 'medium'],
    not_checked: ['Not checked', 'outline'],
    not_applicable: ['Not applicable', 'default'],
};

const ROBOTS = {
    allowed: ['Allowed', 'ok'],
    blocked: ['Blocked', 'serious'],
    partly_blocked: ['Partly blocked', 'medium'],
    not_checked: ['Not checked', 'outline'],
};

const ROBOTS_FILE = {
    fetched: 'robots.txt was read for this check.',
    missing: 'The site has no robots.txt (it answered 4xx), so nothing in it restricts any crawler.',
    unavailable: 'robots.txt could not be read (a server error or no answer), so the crawler rules below are not evaluated.',
};

const METHOD = {
    robots_txt_rules: 'Saved robots.txt rules',
    raw_html: 'Raw HTML',
    raw_html_and_rendered_sample: 'Raw HTML, plus the rendered sample',
    internal_links: 'Internal links',
    existing_findings: 'Existing SEO findings',
};

function StatusBadge({ status }) {
    const [label, variant] = STATUS[status] ?? [status, 'outline'];
    return <Badge variant={variant}>{label}</Badge>;
}

function Examples({ title, items, host, render }) {
    if (!items?.length) return null;
    return (
        <div>
            <p className="text-xs font-semibold text-muted-foreground">{title}</p>
            <ul className="mt-1 space-y-1">
                {items.map((it, i) => (
                    <li key={it.url ?? i} className="text-xs">
                        <SafeLink url={it.url} host={host} />
                        {render && <span className="text-muted-foreground"> · {render(it)}</span>}
                    </li>
                ))}
            </ul>
        </div>
    );
}

/** The evidence lines that matter for each check, in plain words. */
function Evidence({ check, host }) {
    const e = check.evidence ?? {};
    switch (check.id) {
        case 'search_retrieval_access':
        case 'training_controls':
            return <p className="text-xs text-muted-foreground">{e.matching}</p>;
        case 'raw_html_content':
            return (
                <div className="space-y-3">
                    <Examples title="Look like JavaScript shells" items={e.javascript_shell_examples} host={host} render={(x) => `${num(x.words)} words in raw HTML${x.rendered_checked ? ', rendered' : ', not rendered'}`} />
                    <Examples title="Little text in the raw HTML" items={e.little_text_examples} host={host} render={(x) => `${num(x.words)} words`} />
                    <Examples title="More text after rendering" items={e.more_text_after_rendering_examples} host={host} render={(x) => `${num(x.raw_words)} words raw, ${num(x.rendered_words)} rendered`} />
                    <p className="text-xs text-muted-foreground">{e.note}</p>
                </div>
            );
        case 'empty_page_guard':
            return (
                <div className="space-y-3">
                    {(e.groups ?? []).map((g) => (
                        <Examples key={g.group_id} title="Same template-only text" items={g.example_urls.map((url) => ({ url }))} host={host} />
                    ))}
                    <p className="text-xs text-muted-foreground">Rules: {e.rules}</p>
                </div>
            );
        case 'structured_data':
            return (
                <div className="space-y-3">
                    {e.types?.length > 0 && (
                        <div className="flex flex-wrap gap-1.5">
                            {e.types.map((t) => <Badge key={t.type} variant="outline">{t.type} · {num(t.pages)}</Badge>)}
                        </div>
                    )}
                    <Examples title="Blocks that could not be parsed" items={e.invalid_examples} host={host} />
                    <p className="text-xs text-muted-foreground">{e.scope}</p>
                </div>
            );
        case 'about_contact':
            return (
                <div className="space-y-1 text-xs">
                    {['about', 'contact'].map((k) => {
                        const v = e[k];
                        return (
                            <p key={k}>
                                <span className="font-semibold capitalize">{k}: </span>
                                {v ? (
                                    <>
                                        <SafeLink url={v.url} host={host} />
                                        <span className="text-muted-foreground"> · linked from {num(v.linked_from_pages)} page(s){v.linked_from_start_page ? ', including the start page' : ''} · {v.target_state.replaceAll('_', ' ')}{v.target_status ? ` (HTTP ${v.target_status})` : ''}</span>
                                    </>
                                ) : (
                                    <span className="text-muted-foreground">not found{e.crawl_complete ? '' : ' on the pages checked'}</span>
                                )}
                            </p>
                        );
                    })}
                    <p className="text-muted-foreground">{e.method}</p>
                </div>
            );
        default:
            return null;
    }
}

function CheckRow({ check, host }) {
    return (
        <li className="px-4 py-4">
            <div className="flex flex-wrap items-center gap-2">
                <StatusBadge status={check.status} />
                <h3 className="text-sm font-semibold">{check.title}</h3>
                {check.confidence === 'heuristic' && <Badge variant="outline" className="border-dashed">Likely</Badge>}
            </div>
            <p className="mt-1.5 text-sm">{check.summary}</p>
            <p className="mt-1 text-sm text-muted-foreground">{check.suggested_action}</p>
            <p className="mt-2 text-xs text-muted-foreground">
                {METHOD[check.method] ?? check.method}
                {check.observed_at && ` · observed ${dateTime(check.observed_at)}`}
                {check.not_rechecked > 0 && ` · does not cover ${num(check.not_rechecked)} page(s) the crawl could not read`}
            </p>
            {check.related_findings?.length > 0 && (
                <p className="mt-2 text-xs">
                    <span className="text-muted-foreground">In All issues: </span>
                    {check.related_findings.map((r, i) => (
                        <span key={r.rule}>{i > 0 && ', '}{r.name} ({num(r.count)})</span>
                    ))}
                </p>
            )}
            <details className="mt-2">
                <summary className="cursor-pointer text-xs font-medium text-primary">Evidence</summary>
                <div className="mt-2"><Evidence check={check} host={host} /></div>
            </details>
        </li>
    );
}

function AgentTable({ title, description, agents }) {
    if (!agents.length) return null;
    return (
        <Card>
            <CardHeader>
                <CardTitle>{title}</CardTitle>
                <CardDescription>{description}</CardDescription>
            </CardHeader>
            <ul className="divide-y divide-hairline">
                {agents.map((a) => {
                    const r = a.robots ?? {};
                    const [label, variant] = ROBOTS[r.status] ?? [r.status, 'outline'];
                    const docs = safeHref(a.docs);
                    return (
                        <li key={a.token} className="px-4 py-3 text-sm">
                            <div className="flex flex-wrap items-center gap-2">
                                <span className="font-mono font-semibold">{a.token}</span>
                                {a.operator && <span className="text-xs text-muted-foreground">{a.operator}</span>}
                                <Badge variant={variant} className="ml-auto">{label}</Badge>
                            </div>
                            <p className="mt-1 text-xs">{r.statement}</p>
                            {a.description && (
                                <p className="mt-1 text-xs text-muted-foreground">
                                    {a.description}{a.note ? ` ${a.note}` : ''}
                                    {docs && <> <a href={docs} target="_blank" rel="noopener noreferrer nofollow" className="text-primary hover:underline">Operator documentation</a></>}
                                </p>
                            )}
                        </li>
                    );
                })}
            </ul>
        </Card>
    );
}

export default function AnswerReadiness({ data, host }) {
    if (!data) {
        return (
            <p className="rounded-md border border-dashed border-border bg-card p-4 text-sm text-muted-foreground">
                This check was analysed before AI Answer Readiness existed. Run a new check to see it.
            </p>
        );
    }
    const c = data.counts ?? {};
    const crawl = data.crawl ?? {};
    const agents = data.agents ?? [];
    return (
        <div className="space-y-4">
            <Card>
                <CardHeader>
                    <CardTitle>{data.name}</CardTitle>
                    <CardDescription>{data.explanation}</CardDescription>
                </CardHeader>
                <CardContent className="space-y-3 text-sm">
                    <div className="flex flex-wrap gap-2">
                        <Badge variant="ok">{num(c.passed)} passed</Badge>
                        <Badge variant="medium">{num(c.needs_review)} need review</Badge>
                        <Badge variant="outline">{num(c.not_checked)} not checked</Badge>
                        <Badge>{num(c.not_applicable)} not applicable</Badge>
                    </div>
                    <p className="text-muted-foreground">
                        No score. These checks are separate from the SEO health score and the issues list, and do not change them.
                    </p>
                    <p className="text-muted-foreground">
                        Based on the check that finished {crawl.finished_at ? dateTime(crawl.finished_at) : 'recently'}: {num(crawl.pages_readable)} readable page(s), {num(crawl.pages_not_readable)} that could not be read (an error or no answer). {crawl.completeness_note} {crawl.rendering?.note}
                    </p>
                    {crawl.recheck?.sampled > 0 && (
                        <p className="text-muted-foreground">
                            After the crawl, {num(crawl.recheck.sampled)} failed page(s) were asked again one at a time: {num(crawl.recheck.succeeded)} worked, {num(crawl.recheck.still_failing)} still failed. Each result is shown with that page's own issue. The checks below use the crawl's answers.
                        </p>
                    )}
                    {crawl.robots && (
                        <p className="text-muted-foreground">
                            {ROBOTS_FILE[crawl.robots.status] ?? `robots.txt: ${crawl.robots.status}.`}
                            {crawl.robots.fetched_at && ` Read ${dateTime(crawl.robots.fetched_at)}`}
                            {crawl.robots.url && <> from <SafeLink url={crawl.robots.url} host={host} /></>}
                            {crawl.robots.status === 'fetched' && !crawl.robots.text_saved && '. Its text was not saved with this check, so the crawler rules below are not evaluated.'}
                        </p>
                    )}
                </CardContent>
            </Card>

            <Card>
                <CardHeader><CardTitle>Checks</CardTitle></CardHeader>
                <ul className="divide-y divide-hairline">
                    {(data.checks ?? []).map((check) => <CheckRow key={check.id} check={check} host={host} />)}
                </ul>
            </Card>

            <div className="grid gap-4 lg:grid-cols-2">
                <AgentTable
                    title="Search and retrieval"
                    description="Crawlers that show, link or fetch pages for search and AI answers. What robots.txt allows or blocks for each name; not whether a service visited or cited the site."
                    agents={agents.filter((a) => a.group === 'search_retrieval' || a.group === 'other')}
                />
                <AgentTable
                    title="Training-related controls"
                    description="User agents and tokens about AI training. Allowing or blocking them is a policy choice and is not judged."
                    agents={agents.filter((a) => a.group === 'training_control')}
                />
            </div>

            {data.limitations?.length > 0 && (
                <Card>
                    <CardHeader><CardTitle>Limits of this analysis</CardTitle></CardHeader>
                    <CardContent>
                        <ul className="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
                            {data.limitations.map((l) => <li key={l}>{l}</li>)}
                        </ul>
                    </CardContent>
                </Card>
            )}
        </div>
    );
}
