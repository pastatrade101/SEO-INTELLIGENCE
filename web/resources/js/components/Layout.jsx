import { Head, Link, usePage } from '@inertiajs/react';
import { FlaskConical } from 'lucide-react';

export default function Layout({ title, actions, children }) {
    const { app } = usePage().props;
    return (
        <>
            <Head title={title} />
            <div className="min-h-screen">
                <header className="border-b-[3px] border-primary bg-card">
                    <div className="mx-auto flex max-w-[1240px] items-center gap-3 px-4 py-3 sm:px-6">
                        <Link href={app?.home ?? '/'} className="flex items-center gap-2.5 text-foreground no-underline">
                            <span className="grid size-8 place-items-center rounded-md bg-primary text-primary-foreground">
                                <FlaskConical className="size-4" aria-hidden />
                            </span>
                            <span className="leading-tight">
                                <span className="block text-[15px] font-semibold">SEO Check</span>
                                <span className="block text-xs text-muted-foreground">Website health report</span>
                            </span>
                        </Link>
                        <div className="ml-auto flex items-center gap-2 no-print">{actions}</div>
                    </div>
                </header>
                <main className="mx-auto max-w-[1240px] px-4 py-6 sm:px-6">{children}</main>
                <footer className="mx-auto max-w-[1240px] px-4 pb-8 text-xs text-muted-foreground sm:px-6">
                    SEO Check reads public pages the way a search engine does. It does not predict rankings.
                </footer>
            </div>
        </>
    );
}
