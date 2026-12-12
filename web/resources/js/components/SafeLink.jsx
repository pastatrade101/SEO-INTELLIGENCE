import { path, safeHref } from '@/lib/format';
import { cn } from '@/lib/utils';

// A crawled address: shown as text, linked only when it is http(s).
export default function SafeLink({ url, host, className, children }) {
    const href = safeHref(url);
    const text = children ?? path(url, host);
    if (!href) return <span className={cn('font-mono text-[13px] break-all', className)}>{text}</span>;
    return (
        <a href={href} target="_blank" rel="noopener noreferrer nofollow" className={cn('font-mono text-[13px] break-all text-primary hover:underline', className)} title={url}>
            {text}
        </a>
    );
}
