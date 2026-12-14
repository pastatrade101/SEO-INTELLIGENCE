import { useForm } from '@inertiajs/react';
import { Loader2 } from 'lucide-react';
import AdminLayout from '@/components/admin/AdminLayout';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { num } from '@/lib/format';

function Field({ id, label, hint, error, children }) {
    return (
        <div>
            <label htmlFor={id} className="text-sm font-medium">{label}</label>
            <div className="mt-1.5">{children}</div>
            {error ? <p id={`${id}-error`} role="alert" className="mt-1 text-sm text-flag-high">{error}</p> : hint && <p className="mt-1 text-xs text-muted-foreground">{hint}</p>}
        </div>
    );
}

// Where a value comes from: saved here, or .env until it is saved.
function Source({ saved, fallback }) {
    return saved ? <Badge variant="ok">Saved here</Badge> : <Badge variant="outline">From .env{fallback !== undefined ? `: ${num(fallback)}` : ''}</Badge>;
}

export default function Settings({ values, fallback, saved, offered, ceilings, default_pause_message }) {
    const form = useForm(values);
    const submit = (e) => { e.preventDefault(); form.put('/admin/settings', { preserveScroll: true, onSuccess: () => form.setDefaults() }); };
    const number = (key) => (e) => form.setData(key, e.target.value === '' ? '' : Number(e.target.value));
    const invalid = (key) => (form.errors[key] ? { 'aria-invalid': true, 'aria-describedby': `${key}-error` } : {});
    const isSaved = (key) => saved.includes(key);

    return (
        <AdminLayout title="Settings" active="settings">
            <div className="report-heading">
                <div>
                    <p className="report-kicker">Admin</p>
                    <h1>Settings</h1>
                    <p>How the public check works. Saved here, these replace the values in .env.</p>
                </div>
            </div>
            <form onSubmit={submit} className="grid max-w-3xl gap-[18px]" noValidate>
                <Card>
                    <CardHeader><CardTitle>Page limits</CardTitle><Source saved={isSaved('default_page_limit') || isSaved('max_page_limit')} /></CardHeader>
                    <CardContent className="grid gap-4 sm:grid-cols-2">
                        <Field id="default_page_limit" label="Default page limit" hint={`Chosen on the form unless the visitor picks another. .env: ${num(fallback.default_page_limit)}`} error={form.errors.default_page_limit}>
                            <Input id="default_page_limit" type="number" inputMode="numeric" min={10} max={form.data.max_page_limit || ceilings.page_limit} value={form.data.default_page_limit} onChange={number('default_page_limit')} {...invalid('default_page_limit')} />
                        </Field>
                        <Field id="max_page_limit" label="Maximum page limit" hint={`The biggest limit a visitor can pick (up to ${num(ceilings.page_limit)}). .env: ${num(fallback.max_page_limit)}`} error={form.errors.max_page_limit}>
                            <Input id="max_page_limit" type="number" inputMode="numeric" min={10} max={ceilings.page_limit} value={form.data.max_page_limit} onChange={number('max_page_limit')} {...invalid('max_page_limit')} />
                        </Field>
                        <p className="text-xs text-muted-foreground sm:col-span-2">The form offers now: {offered.map((n) => num(n)).join(', ')} pages.</p>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader><CardTitle>Keep time</CardTitle><Source saved={isSaved('keep_hours')} fallback={fallback.keep_hours} /></CardHeader>
                    <CardContent>
                        <Field id="keep_hours" label="Hours a check is kept" hint={`After this many hours a finished check, its report and the engine's data for the site are deleted (seo:prune, every hour). 0 keeps them. Up to ${num(ceilings.keep_hours)}.`} error={form.errors.keep_hours}>
                            <Input id="keep_hours" type="number" inputMode="numeric" min={0} max={ceilings.keep_hours} className="max-w-40" value={form.data.keep_hours} onChange={number('keep_hours')} {...invalid('keep_hours')} />
                        </Field>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <div><CardTitle>Pause new checks</CardTitle><CardDescription className="mt-1">Checks already running carry on.</CardDescription></div>
                        {form.data.checks_paused ? <Badge variant="high">Paused</Badge> : <Badge variant="ok">Open</Badge>}
                    </CardHeader>
                    <CardContent className="grid gap-4">
                        <label className="flex items-center gap-3 text-sm font-medium" htmlFor="checks_paused">
                            <input id="checks_paused" type="checkbox" className="size-4 accent-[var(--primary)]" checked={form.data.checks_paused} onChange={(e) => form.setData('checks_paused', e.target.checked)} />
                            Pause new checks and show this message on the home page
                        </label>
                        <Field id="pause_message" label="Message for visitors" hint={`Empty uses: “${default_pause_message}”`} error={form.errors.pause_message}>
                            <Textarea id="pause_message" maxLength={300} rows={3} placeholder={default_pause_message} value={form.data.pause_message} onChange={(e) => form.setData('pause_message', e.target.value)} {...invalid('pause_message')} />
                        </Field>
                    </CardContent>
                </Card>

                <div className="flex items-center gap-3">
                    <Button type="submit" disabled={form.processing}>{form.processing ? <><Loader2 className="animate-spin" aria-hidden /> Saving…</> : 'Save settings'}</Button>
                    {form.isDirty && !form.processing && <span className="text-sm text-muted-foreground">Unsaved changes</span>}
                </div>
            </form>
        </AdminLayout>
    );
}
