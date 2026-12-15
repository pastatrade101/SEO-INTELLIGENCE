import { Badge } from '@/components/ui/badge';

// Small pieces shared by the Client Site Monitor pages.

const LIGHTS = {
    green: ['bg-flag-ok', 'All checks pass'],
    amber: ['bg-sev-medium', 'Needs a look'],
    red: ['bg-flag-high', 'Down or failing'],
    grey: ['bg-muted-foreground/40', 'Not checked yet, or paused'],
};

export function Light({ light, className = '' }) {
    const [bg, label] = LIGHTS[light] ?? LIGHTS.grey;
    return <span role="img" aria-label={label} title={label} className={`inline-block size-3 shrink-0 rounded-full ${bg} ${className}`} />;
}

export function MonitorState({ state }) {
    if (state === 'up') return <Badge variant="ok">Up</Badge>;
    if (state === 'degraded') return <Badge variant="medium">Slow or warning</Badge>;
    if (state === 'down') return <Badge variant="high">Down</Badge>;
    if (state === 'off') return <Badge variant="outline">Off</Badge>;
    return <Badge variant="default">Not checked yet</Badge>;
}

export function Severity({ severity }) {
    if (severity === 'critical') return <Badge variant="critical">Critical</Badge>;
    if (severity === 'warning') return <Badge variant="medium">Warning</Badge>;
    return <Badge variant="info">Info</Badge>;
}

export function IncidentStatus({ status }) {
    if (status === 'open') return <Badge variant="high">Open</Badge>;
    if (status === 'acknowledged') return <Badge variant="low">Acknowledged</Badge>;
    return <Badge variant="ok">Resolved</Badge>;
}

export const SITE_STATUS = { trial: 'Trial', active: 'Active', paused: 'Paused', cancelled: 'Cancelled' };

export function every(seconds) {
    if (!seconds) return '–';
    if (seconds < 3600) return `every ${Math.round(seconds / 60)} min`;
    if (seconds < 86400) return `every ${Math.round(seconds / 3600)} h`;
    return `every ${Math.round(seconds / 86400)} day${seconds >= 172800 ? 's' : ''}`;
}

export const KIND_LABEL = { http: 'Home page', ssl: 'Certificate', dns: 'DNS', robots: 'robots.txt', sitemap: 'Sitemap', form: 'Form', submit: 'Test message' };
