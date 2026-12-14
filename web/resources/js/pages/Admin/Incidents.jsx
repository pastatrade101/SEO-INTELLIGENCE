import { router } from '@inertiajs/react';
import AdminLayout from '@/components/admin/AdminLayout';
import IncidentList from '@/components/admin/IncidentList';
import { Card } from '@/components/ui/card';
import { Select } from '@/components/ui/select';

const FILTERS = [['', 'Current and recent'], ['open', 'Open'], ['acknowledged', 'Acknowledged'], ['resolved', 'Resolved']];

// Problems the monitor found on client sites. Acknowledging stops the
// hourly reminders; a problem that clears by itself resolves on its own.
export default function Incidents({ incidents, status, error }) {
    const filter = (value) => router.get(window.location.pathname, value ? { status: value } : {}, { preserveState: true, preserveScroll: true });

    return (
        <AdminLayout title="Incidents" active="incidents">
            <header className="report-heading admin-heading">
                <div className="admin-heading-row">
                    <div>
                        <p className="report-kicker">Client sites</p>
                        <h1>Incidents</h1>
                    </div>
                    <div>
                        <Select id="status" aria-label="Show" className="h-9" value={status} onChange={(e) => filter(e.target.value)}>
                            {FILTERS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
                        </Select>
                    </div>
                </div>
                <p className="mt-2">One incident per site and problem while it lasts. It closes by itself when the check passes again.</p>
            </header>
            {error && <div role="alert" className="report-notice border-flag-high/30 bg-flag-high-bg text-flag-high">The engine did not answer: {error}</div>}
            <Card><IncidentList incidents={incidents} empty="Nothing here. Every watched site is fine." /></Card>
        </AdminLayout>
    );
}
