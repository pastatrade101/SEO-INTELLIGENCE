import { forwardRef } from 'react';
import { cn } from '@/lib/utils';

// A styled native select: it keeps the phone's own picker and full keyboard
// support, which matters more here than a custom listbox.
export const Select = forwardRef(function Select({ className, children, ...props }, ref) {
    return (
        <select
            ref={ref}
            className={cn(
                'h-11 rounded-md border border-input bg-card px-3 pr-8 text-sm text-foreground focus-visible:outline-2 focus-visible:outline-primary',
                className,
            )}
            {...props}
        >
            {children}
        </select>
    );
});
