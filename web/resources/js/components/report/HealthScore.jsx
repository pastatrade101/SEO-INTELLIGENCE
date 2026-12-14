import { ArrowRight, Gauge, Info, RotateCw, TriangleAlert } from 'lucide-react';
import { num } from '@/lib/format';

/** CSS modifier for a Technical SEO Health band (the band is always written out too). */
export function bandClass(band) {
    if (band === 'strong_foundation') return 'is-strong';
    if (band === 'needs_improvement') return 'is-improve';
    if (band === 'needs_attention') return 'is-attention';
    return 'is-none';
}

/**
 * Compact score for lists: "72/100 · Needs improvement". Screen readers get
 * one plain phrase ("72 out of 100, Needs improvement") instead of the split
 * visible pieces.
 */
export function HealthTag({ score, label, band }) {
    if (score == null) return null;
    return (
        <span className={`health-tag ${bandClass(band)}`}>
            <span className="sr-only">{score} out of 100, {label}</span>
            <span aria-hidden className="contents"><strong>{score}</strong>/100 · {label}</span>
        </span>
    );
}

/** One plain line under the report title: crawl status and why, with a link to the details. */
export function CrawlStatus({ health, onDetails }) {
    if (!health) return null;
    const status = health.crawl_status;
    return (
        <div className={`crawl-status is-${status}`} role="status">
            {status === 'complete' ? <Gauge size={17} aria-hidden /> : <TriangleAlert size={17} aria-hidden />}
            <p><strong>{health.crawl_status_label}:</strong> {health.crawl_note}</p>
            <button type="button" onClick={onDetails}>What was checked <ArrowRight size={14} aria-hidden /></button>
        </div>
    );
}

/** Technical SEO Health: score, written band, pages and completeness, main factors, method. */
export function HealthCard({ health, onFactor }) {
    if (!health) return null;
    const has = health.score != null;
    return (
        <section className={`health-card ${bandClass(health.band)}`} aria-labelledby="health-title">
            <div className="health-top">
                <div>
                    <h2 id="health-title">Technical SEO Health</h2>
                    <p className="health-score" aria-label={has ? `${health.score} out of 100, ${health.label}` : health.label}>
                        {has ? <><strong>{health.score}</strong><span>/100</span></> : <strong className="health-none">No score</strong>}
                        <span className="health-band">{health.label}</span>
                    </p>
                    <p className="health-meta">{num(health.pages_checked)} pages checked <span aria-hidden>·</span> {health.crawl_status_label}</p>
                </div>
                {has && <div className="health-meter" aria-hidden="true"><span style={{ width: `${health.score}%` }} /><i style={{ left: '50%' }} /><i style={{ left: '80%' }} /></div>}
            </div>
            {health.crawl_status === 'unavailable' && <p className="health-limit">{health.crawl_note}</p>}
            {health.factors?.length > 0 && (
                <div className="health-factors">
                    <h3>Main factors that lowered the score</h3>
                    <ol>
                        {health.factors.slice(0, 3).map((factor) => (
                            <li key={factor.rule_id}>
                                <button type="button" onClick={() => onFactor?.(factor.rule_id)}>
                                    <span><strong>{factor.title}</strong><small>{factor.area_label} · {num(factor.observed)} in this check{factor.shares_root_cause ? ' · some counted once with a related issue' : ''}</small></span>
                                    <em>−{factor.points.toFixed(1)}</em>
                                    <ArrowRight size={15} aria-hidden />
                                </button>
                            </li>
                        ))}
                    </ol>
                </div>
            )}
            {health.ceiling && <p className="health-note"><strong>Capped at {health.ceiling.max}:</strong> {health.ceiling.reason}</p>}
            {health.not_rechecked > 0 && <p className="health-note">Not counted: {num(health.not_rechecked)} older findings that this check could not recheck.</p>}
            <details className="health-method">
                <summary><Info size={15} aria-hidden /> How this score works</summary>
                <ul>{(health.method ?? []).map((line) => <li key={line}>{line}</li>)}</ul>
                {health.limitations?.length > 0 && <><h4>What this score cannot see</h4><ul>{health.limitations.map((line) => <li key={line}>{line}</li>)}</ul></>}
            </details>
            <p className="health-disclaimer">{health.disclaimer}</p>
        </section>
    );
}

/** Plain-language notes: counts inflated by a partial crawl, fixes from the measurements, the check's speed, a bigger re-run. */
export function ReportNotes({ insights, onRule, onAgain, againLimit }) {
    if (!insights) return null;
    const { caveats = [], fixes = [], tool_speed: speed, rerun } = insights;
    if (!caveats.length && !fixes.length && !speed && !rerun) return null;
    return (
        <>
            {(rerun || caveats.length > 0) && (
                <section className="notes-card" aria-labelledby="notes-read-title">
                    <h3 id="notes-read-title">Read these numbers with care</h3>
                    {rerun && (
                        <div className="note-row">
                            <p>{rerun.text}</p>
                            {onAgain && againLimit && <button type="button" className="note-action" onClick={() => onAgain(againLimit)}><RotateCw size={14} aria-hidden /> Check again with {num(againLimit)} pages</button>}
                        </div>
                    )}
                    {caveats.map((c) => (
                        <div className="note-row" key={c.rule_id}>
                            <p><strong>{c.title}.</strong> {c.text}</p>
                            <button type="button" className="note-link" onClick={() => onRule?.(c.rule_id)}>See these pages <ArrowRight size={14} aria-hidden /></button>
                        </div>
                    ))}
                </section>
            )}
            {(fixes.length > 0 || speed) && (
                <section className="notes-card" aria-labelledby="notes-fix-title">
                    <h3 id="notes-fix-title">Speed and crawling, biggest first</h3>
                    {fixes.length > 0 && <p className="notes-sub">Worked out from this check’s measurements.</p>}
                    {fixes.length > 0 && (
                        <ol className="fix-list">
                            {fixes.map((f, i) => (
                                <li key={f.title}>
                                    <span className="priority-number">{i + 1}</span>
                                    <div>
                                        <strong>{f.title}</strong>
                                        <p>{f.text}</p>
                                        {f.rule_id && <button type="button" className="note-link" onClick={() => onRule?.(f.rule_id)}>See the affected pages <ArrowRight size={14} aria-hidden /></button>}
                                    </div>
                                </li>
                            ))}
                        </ol>
                    )}
                    {speed && <p className="notes-speed"><strong>This check’s own speed:</strong> {speed}</p>}
                </section>
            )}
        </>
    );
}
