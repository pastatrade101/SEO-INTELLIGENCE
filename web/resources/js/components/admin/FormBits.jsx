import { every } from '@/components/admin/MonitorBits';
import { num } from '@/lib/format';
import { cn } from '@/lib/utils';

// Form pieces for the admin popups.

export function Field({ id, label, hint, error, children, className }) {
    return (
        <div className={className}>
            <label htmlFor={id} className="text-sm font-medium">{label}</label>
            <div className="mt-1.5">{children}</div>
            {error ? <p className="mt-1.5 text-xs text-flag-high">{error}</p> : hint && <p className="mt-1.5 text-xs text-muted-foreground">{hint}</p>}
        </div>
    );
}

// A row of radio buttons drawn as one switch (Trial | Active).
export function Segmented({ name, label, value, options, onChange }) {
    return (
        <fieldset className="min-w-0">
            <legend className="text-sm font-medium">{label}</legend>
            <div className="mt-1.5 flex w-full rounded-lg border border-border bg-muted/60 p-1 sm:inline-flex sm:w-auto">
                {options.map(([v, text]) => (
                    <label
                        key={v}
                        className={cn(
                            'flex-1 cursor-pointer rounded-md px-3 py-1.5 text-center text-sm whitespace-nowrap transition-colors has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-primary sm:flex-none',
                            value === v ? 'bg-card font-medium text-foreground shadow-sm' : 'text-muted-foreground hover:text-foreground',
                        )}
                    >
                        <input type="radio" name={name} value={v} checked={value === v} onChange={() => onChange(v)} className="sr-only" />
                        {text}
                    </label>
                ))}
            </div>
        </fieldset>
    );
}

export function fee(plan) {
    return plan.monthly_fee != null && plan.monthly_fee !== '' ? `${plan.currency} ${num(Number(plan.monthly_fee))} a month` : 'Price not set';
}

// The plans as cards to pick from: name, how often the home page is checked, price.
export function PlanCards({ plans, value, onChange, error }) {
    return (
        <fieldset className="min-w-0">
            <legend className="text-sm font-medium">Plan</legend>
            <div className="mt-1.5 grid gap-2 sm:grid-cols-3">
                {plans.map((p) => {
                    const on = value === p.id;
                    return (
                        <label
                            key={p.id}
                            className={cn(
                                'cursor-pointer rounded-xl border px-3 py-2.5 transition-colors sm:p-3 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-primary',
                                on ? 'border-primary bg-muted/50 ring-1 ring-primary' : 'border-border hover:border-muted-foreground/50',
                            )}
                        >
                            <input type="radio" name="plan" value={p.id} checked={on} onChange={() => onChange(p.id)} className="sr-only" />
                            <span className="flex items-center justify-between gap-2">
                                <span className="font-medium">{p.name}</span>
                                <span className={cn('grid size-4 shrink-0 place-items-center rounded-full border', on ? 'border-primary bg-primary' : 'border-input bg-card')}>
                                    {on && <span className="size-1.5 rounded-full bg-primary-foreground" />}
                                </span>
                            </span>
                            <span className="mt-1 block text-xs text-muted-foreground">Home page {every(p.http_interval_seconds)}<span className="sm:hidden"> · {fee(p)}</span></span>
                            <span className="mt-2 hidden text-xs font-medium tabular-nums sm:block">{fee(p)}</span>
                        </label>
                    );
                })}
            </div>
            {error && <p className="mt-1.5 text-xs text-flag-high">{error}</p>}
        </fieldset>
    );
}
