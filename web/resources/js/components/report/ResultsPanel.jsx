import RangeBar from '@/components/RangeBar';
import { Badge } from '@/components/ui/badge';
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { cn } from '@/lib/utils';

/**
 * The lab-style "Results" table: each measured value beside SEO Check's own
 * target. An H flag marks a value above its target.
 */
export default function ResultsPanel({ rows }) {
    if (!rows?.length) return null;
    const high = rows.filter((r) => r.flag === 'high').length;
    return (
        <Card>
            <CardHeader>
                <CardTitle>Results</CardTitle>
                <CardDescription>
                    {high === 0 ? 'All results within range' : `${high} of ${rows.length} outside the healthy range`}
                </CardDescription>
            </CardHeader>
            <div className="overflow-x-auto">
                <table className="w-full text-sm">
                    <thead>
                        <tr className="border-b border-hairline text-left text-xs text-muted-foreground">
                            <th scope="col" className="px-4 py-2 font-semibold">Test</th>
                            <th scope="col" className="px-2 py-2 text-right font-semibold">Result</th>
                            <th scope="col" className="w-10 px-2 py-2 text-center font-semibold"><abbr title="Flag: H means above the healthy range" className="no-underline">Flag</abbr></th>
                            <th scope="col" className="hidden w-[28%] px-3 py-2 font-semibold sm:table-cell">Where it sits</th>
                            <th scope="col" className="px-4 py-2 font-semibold">Healthy range</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rows.map((r) => (
                            <tr key={r.key} className={cn('border-b border-hairline last:border-0', r.flag === 'high' && 'bg-flag-high-bg/40')}>
                                <th scope="row" className="px-4 py-2.5 text-left font-normal">{r.label}</th>
                                <td className={cn('px-2 py-2.5 text-right font-mono tabular-nums', r.flag === 'high' && 'font-semibold text-flag-high')}>
                                    {r.display}
                                </td>
                                <td className="px-2 py-2.5 text-center">
                                    {r.flag === 'high' ? <Badge variant="high" title="Above the healthy range">H</Badge> : <span className="sr-only">{r.flag === 'ok' ? 'In range' : 'No target'}</span>}
                                </td>
                                <td className="hidden px-3 py-2.5 sm:table-cell">
                                    <RangeBar value={r.value} target={r.target} flag={r.flag} />
                                </td>
                                <td className="px-4 py-2.5 text-muted-foreground">{r.target_label}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
            <p className="border-t border-hairline px-4 py-2 text-xs text-muted-foreground">
                Healthy ranges are SEO Check's rules of thumb, not Google rules. Response-time ranges follow web.dev's server response guidance.
            </p>
        </Card>
    );
}
