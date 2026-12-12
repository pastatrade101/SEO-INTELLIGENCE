import { cn } from '@/lib/utils';

/**
 * "Where it sits": the result as a marker on a scale whose left part is the
 * healthy range, like the reference bar on a lab report. Values far past the
 * target are pinned to the right end.
 */
export default function RangeBar({ value, target, flag }) {
    if (value === null || value === undefined) return <span className="text-muted-foreground">–</span>;
    if (target === null || target === undefined) {
        return <div className="h-2 w-full rounded-full bg-muted" title="No target: for information" />;
    }
    // Scale: target sits at 40 % of the bar; the right end is 2.5x the target
    // (or 1 when the target is 0, which turns the scale into "none vs some").
    const max = target > 0 ? target * 2.5 : Math.max(1, value) * 1.25;
    const healthyEnd = target > 0 ? 40 : 6;
    const pos = target > 0 ? Math.min(100, (value / max) * 100) : value === 0 ? 3 : Math.min(100, 20 + (value / max) * 80);
    return (
        <div className="relative h-2 w-full rounded-full bg-muted" aria-hidden>
            <div className="absolute inset-y-0 left-0 rounded-l-full bg-range" style={{ width: `${healthyEnd}%` }} />
            <div
                className={cn(
                    'absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-card',
                    flag === 'high' ? 'bg-flag-high' : 'bg-flag-ok',
                )}
                style={{ left: `${Math.max(2, Math.min(98, pos))}%` }}
            />
        </div>
    );
}
