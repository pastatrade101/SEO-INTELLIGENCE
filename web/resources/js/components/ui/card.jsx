import { cn } from '@/lib/utils';

export function Card({ className, ...props }) {
    return <section className={cn('rounded-lg border border-border bg-card text-card-foreground', className)} {...props} />;
}

export function CardHeader({ className, ...props }) {
    return <div className={cn('flex items-baseline justify-between gap-3 border-b border-hairline px-4 py-3', className)} {...props} />;
}

export function CardTitle({ className, as: Tag = 'h2', ...props }) {
    return <Tag className={cn('label-caps text-foreground', className)} {...props} />;
}

export function CardDescription({ className, ...props }) {
    return <p className={cn('text-xs text-muted-foreground', className)} {...props} />;
}

export function CardContent({ className, ...props }) {
    return <div className={cn('p-4', className)} {...props} />;
}
