import { Link } from '@inertiajs/react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { buttonVariants } from '@/components/ui/button';
import { num } from '@/lib/format';

// "1–25 of 80" with previous and next pages.
export default function Pager({ page, noun }) {
    if (!page.total) return null;
    const link = (href, label, Icon, after = false) => href
        ? <Link href={href} preserveScroll className={buttonVariants({ variant: 'outline', size: 'sm' })}>{!after && <Icon aria-hidden />}{label}{after && <Icon aria-hidden />}</Link>
        : <span className={buttonVariants({ variant: 'outline', size: 'sm' }) + ' pointer-events-none opacity-50'} aria-disabled>{!after && <Icon aria-hidden />}{label}{after && <Icon aria-hidden />}</span>;
    return (
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-hairline px-4 py-3 text-sm text-muted-foreground">
            <span>{num(page.from)}–{num(page.to)} of {num(page.total)} {noun}</span>
            <span className="flex gap-2">{link(page.prev, 'Newer', ChevronLeft)}{link(page.next, 'Older', ChevronRight, true)}</span>
        </div>
    );
}
