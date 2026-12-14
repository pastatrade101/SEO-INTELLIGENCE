import { router } from '@inertiajs/react';
import { Search } from 'lucide-react';
import { useState } from 'react';
import AdminLayout from '@/components/admin/AdminLayout';
import CheckTable from '@/components/admin/CheckTable';
import Pager from '@/components/admin/Pager';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { num } from '@/lib/format';

const STATUSES = [['', 'All'], ['running', 'Running'], ['done', 'Done'], ['failed', 'Failed'], ['cancelled', 'Stopped']];

export default function Checks({ checks, filters, counts }) {
    const [q, setQ] = useState(filters.q);
    const apply = (next) => router.get(window.location.pathname, Object.fromEntries(Object.entries({ ...filters, q, ...next }).filter(([, v]) => v)), { preserveState: true, preserveScroll: true });
    const all = Object.values(counts).reduce((a, b) => a + b, 0);

    return (
        <AdminLayout title="Checks" active="checks">
            <div className="report-heading">
                <div>
                    <p className="report-kicker">Admin</p>
                    <h1>Checks</h1>
                    <p>Every check started on the public page, until it is deleted after the keep time. Only you can see this list.</p>
                </div>
            </div>
            <Card>
                <form className="flex flex-wrap items-end gap-3 border-b border-hairline p-4" onSubmit={(e) => { e.preventDefault(); apply({}); }} role="search">
                    <div className="min-w-56 flex-1">
                        <label htmlFor="q" className="text-xs font-medium text-muted-foreground">Domain</label>
                        <Input id="q" className="mt-1 h-9 text-sm" placeholder="example.com" value={q} onChange={(e) => setQ(e.target.value)} />
                    </div>
                    <div>
                        <label htmlFor="status" className="text-xs font-medium text-muted-foreground">Status</label>
                        <Select id="status" className="mt-1 block h-9" value={filters.status} onChange={(e) => apply({ status: e.target.value })}>
                            {STATUSES.map(([value, label]) => <option key={value} value={value}>{label} ({num(value ? counts[value] ?? 0 : all)})</option>)}
                        </Select>
                    </div>
                    <Button type="submit" variant="outline" className="h-9"><Search aria-hidden />Search</Button>
                </form>
                <CheckTable checks={checks.rows} />
                <Pager page={checks} noun="checks" />
            </Card>
        </AdminLayout>
    );
}
