import { useMemo } from 'react';
import EChart from '@/components/EChart';
import { severityColor } from '@/components/Severity';
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { SEVERITY, shortDate } from '@/lib/format';

const KEYS = ['critical', 'high', 'medium', 'low'];

export default function TrendChart({ trend }) {
    const points = (trend ?? []).filter((t) => t.open_by_severity);
    const option = useMemo(
        () => (c) => ({
            grid: { left: 36, right: 8, top: 28, bottom: 24 },
            legend: { top: 0, left: 0, itemWidth: 10, itemHeight: 10, textStyle: { fontSize: 11, color: c.text } },
            tooltip: { trigger: 'axis', axisPointer: { type: 'shadow' } },
            xAxis: { type: 'category', data: points.map((p) => shortDate(p.finished_at)), axisTick: { show: false }, axisLine: { lineStyle: { color: c.axis } }, axisLabel: { color: c.text } },
            yAxis: { type: 'value', minInterval: 1, splitLine: { lineStyle: { color: c.split } }, axisLabel: { color: c.text } },
            series: KEYS.map((k) => ({
                name: SEVERITY[k],
                type: 'bar',
                stack: 'open',
                barMaxWidth: 28,
                itemStyle: { color: c.sev[k] ?? severityColor[k] },
                data: points.map((p) => p.open_by_severity[k] ?? 0),
            })),
        }),
        [points],
    );

    return (
        <Card>
            <CardHeader>
                <CardTitle>Trend</CardTitle>
                <CardDescription>Open issues after each check</CardDescription>
            </CardHeader>
            <div className="px-3 pb-3 pt-2">
                {points.length < 2 ? (
                    <p className="px-1 py-6 text-sm text-muted-foreground">
                        {points.length === 0 ? 'No earlier checks yet.' : 'The trend appears after the next check of this site.'}
                    </p>
                ) : (
                    <EChart option={option} height={200} label={`Open issues over the last ${points.length} checks`} />
                )}
            </div>
        </Card>
    );
}
