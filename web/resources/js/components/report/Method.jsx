import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { dateTime, duration, num } from '@/lib/format';

export default function Method({ basis }) {
    const c = basis.crawl;
    return (
        <Card>
            <CardHeader>
                <CardTitle>Method</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 text-sm">
                <p>{basis.statement}</p>
                {c && (
                    <dl className="grid grid-cols-2 gap-x-3 gap-y-1 text-xs">
                        <dt className="text-muted-foreground">Finished</dt><dd>{dateTime(c.finished_at)}</dd>
                        <dt className="text-muted-foreground">Took</dt><dd>{duration(c.duration_seconds) ?? '–'}</dd>
                        <dt className="text-muted-foreground">Pages found</dt><dd className="font-mono">{num(c.pages_discovered)}</dd>
                        <dt className="text-muted-foreground">Pages fetched</dt><dd className="font-mono">{num(c.pages_crawled)}</dd>
                    </dl>
                )}
                {basis.limitations?.length > 0 && (
                    <div>
                        <p className="label-caps text-muted-foreground">Limitations</p>
                        <ul className="mt-1 list-disc space-y-1 pl-4 text-xs">
                            {basis.limitations.map((l) => <li key={l}>{l}</li>)}
                        </ul>
                    </div>
                )}
                <p className="text-xs text-muted-foreground">Findings are what the crawl observed. They are not a ranking prediction.</p>
            </CardContent>
        </Card>
    );
}
