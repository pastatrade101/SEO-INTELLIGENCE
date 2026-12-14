import { Head, useForm } from '@inertiajs/react';
import { Loader2, LockKeyhole } from 'lucide-react';
import BrandMark from '@/components/BrandMark';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';

// Admin sign-in with the owner's Supabase Auth account.
export default function Login({ ready }) {
    const form = useForm({ email: '', password: '' });
    const submit = (e) => {
        e.preventDefault();
        form.post('/admin/login', { onFinish: () => form.reset('password') });
    };

    return (
        <>
            <Head title="Admin sign-in"><meta name="robots" content="noindex, nofollow" /></Head>
            <main className="grid min-h-dvh place-items-center bg-background px-4 py-10">
                <div className="w-full max-w-sm">
                    <div className="site-brand mb-6 justify-center">
                        <span className="site-brand-mark"><BrandMark className="brand-mark-icon" /></span>
                        <span><strong>SEO Check<span className="brand-period">.</span></strong><small>Admin</small></span>
                    </div>
                    <Card>
                        <CardContent className="p-6">
                            <h1 className="flex items-center gap-2 text-lg font-semibold"><LockKeyhole size={18} aria-hidden /> Sign in</h1>
                            <p className="mt-1 text-sm text-muted-foreground">Use your Supabase account. Only admins can open this area.</p>
                            {!ready && <div role="alert" className="report-notice mt-4 border-flag-high/30 bg-flag-high-bg text-flag-high">Sign-in is not set up yet: set SUPABASE_URL and SUPABASE_PUBLISHABLE_KEY in the app's .env.</div>}
                            <form onSubmit={submit} className="mt-5 space-y-4" noValidate>
                                <div>
                                    <label htmlFor="email" className="text-sm font-medium">E-mail</label>
                                    <Input id="email" type="email" autoComplete="username" className="mt-1.5" value={form.data.email} onChange={(e) => form.setData('email', e.target.value)} aria-invalid={form.errors.email ? true : undefined} aria-describedby={form.errors.email ? 'email-error' : undefined} required autoFocus />
                                </div>
                                <div>
                                    <label htmlFor="password" className="text-sm font-medium">Password</label>
                                    <Input id="password" type="password" autoComplete="current-password" className="mt-1.5" value={form.data.password} onChange={(e) => form.setData('password', e.target.value)} aria-invalid={form.errors.password ? true : undefined} required />
                                </div>
                                {(form.errors.email || form.errors.password) && <p id="email-error" role="alert" className="text-sm text-flag-high">{form.errors.email ?? form.errors.password}</p>}
                                <Button type="submit" className="w-full" size="lg" disabled={form.processing}>{form.processing ? <><Loader2 className="animate-spin" aria-hidden /> Checking…</> : 'Sign in'}</Button>
                            </form>
                        </CardContent>
                    </Card>
                </div>
            </main>
        </>
    );
}
