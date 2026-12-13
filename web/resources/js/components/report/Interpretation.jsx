import { Send } from 'lucide-react';
import { severityColor } from '@/components/Severity';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { num } from '@/lib/format';
import { cn } from '@/lib/utils';

const tone = {
    bad: 'bg-flag-high-bg border-flag-high/30',
    warn: 'bg-sev-medium-bg border-sev-medium/30',
    good: 'bg-flag-ok-bg border-flag-ok/30',
    none: 'bg-muted',
};
const word = { bad: 'text-flag-high', warn: 'text-sev-medium', good: 'text-flag-ok', none: 'text-foreground' };

export default function Interpretation({ verdict, severityBar, share, onQuote }) {
    const total = severityBar.reduce((a, s) => a + s.n, 0);
    return (
        <Card className={cn('p-5', tone[verdict.class])}>
            <p className="label-caps text-muted-foreground">Interpretation</p>
            <h2 className={cn('mt-1 text-3xl font-semibold tracking-tight', word[verdict.class])}>{verdict.word}</h2>
            <ul className="mt-3 space-y-1.5 text-sm">
                {verdict.lines.map((l) => <li key={l}>{l}</li>)}
            </ul>
            {total > 0 && (
                <div className="mt-4">
                    <div className="flex h-2.5 overflow-hidden rounded-full bg-card" aria-hidden>
                        {severityBar.map((s) => (
                            <div key={s.key} style={{ width: `${(s.n / total) * 100}%`, background: `var(--sev-${s.key}, ${severityColor[s.key]})` }} />
                        ))}
                    </div>
                    <ul className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs">
                        {severityBar.map((s) => (
                            <li key={s.key} className="flex items-center gap-1.5">
                                <span className="size-2 rounded-full" style={{ background: `var(--sev-${s.key}, ${severityColor[s.key]})` }} aria-hidden />
                                {s.label} <b className="font-mono tabular-nums">{num(s.n)}</b>
                            </li>
                        ))}
                    </ul>
                </div>
            )}
            {share !== null && share !== undefined && (
                <p className="mt-3 text-xs text-muted-foreground">
                    {Math.round(share * 100)}% of checked pages have no urgent or serious issue. This is a share of pages, not an SEO score.
                </p>
            )}
            {onQuote && total > 0 && (
                <Button className="mt-4 w-full no-print" onClick={onQuote}><Send aria-hidden /> Get these fixed: free quote</Button>
            )}
        </Card>
    );
}
