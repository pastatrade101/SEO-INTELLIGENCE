import { cva } from 'class-variance-authority';
import { cn } from '@/lib/utils';

export const badgeVariants = cva(
    'inline-flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-[11px] font-semibold uppercase tracking-wide leading-none whitespace-nowrap',
    {
        variants: {
            variant: {
                default: 'bg-muted text-muted-foreground',
                outline: 'border border-border text-muted-foreground',
                high: 'bg-flag-high-bg text-flag-high',
                ok: 'bg-flag-ok-bg text-flag-ok',
                critical: 'bg-sev-critical-bg text-sev-critical',
                serious: 'bg-sev-high-bg text-sev-high',
                medium: 'bg-sev-medium-bg text-sev-medium',
                low: 'bg-sev-low-bg text-sev-low',
                info: 'bg-sev-info-bg text-sev-info',
            },
        },
        defaultVariants: { variant: 'default' },
    },
);

export function Badge({ className, variant, ...props }) {
    return <span className={cn(badgeVariants({ variant }), className)} {...props} />;
}
