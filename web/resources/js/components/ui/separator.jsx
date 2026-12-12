import { cn } from '@/lib/utils';

export function Separator({ className, ...props }) {
    return <hr className={cn('border-0 border-t border-hairline', className)} {...props} />;
}
