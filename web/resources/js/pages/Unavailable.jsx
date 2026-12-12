import { Link, router, usePage } from '@inertiajs/react';
import Layout from '@/components/Layout';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';

export default function Unavailable({ scan, message }) {
    const { app } = usePage().props;
    return (
        <Layout title={`Report for ${scan.host}`}>
            <Card className="mx-auto max-w-xl">
                <CardContent className="p-6">
                    <h1 className="text-xl font-semibold">The report for <span className="font-mono">{scan.host}</span> isn't available right now</h1>
                    <p className="mt-2 text-sm text-muted-foreground">The check finished, but the report couldn't be loaded from the checker.</p>
                    <p role="alert" className="mt-4 rounded-md bg-flag-high-bg p-3 text-sm text-flag-high">{message}</p>
                    <div className="mt-6 flex flex-wrap gap-2">
                        <Button onClick={() => router.reload()}>Try loading it again</Button>
                        <Button variant="outline" onClick={() => router.post(scan.links.again)}>Check the site again</Button>
                        <Button variant="ghost" asChild><Link href={app.home}>Back to start</Link></Button>
                    </div>
                </CardContent>
            </Card>
        </Layout>
    );
}
