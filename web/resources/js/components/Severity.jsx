import { Badge } from '@/components/ui/badge';
import { severityKey, severityLabel } from '@/lib/format';

const variant = { critical: 'critical', high: 'serious', medium: 'medium', low: 'low', info: 'info' };

export function SeverityBadge({ severity }) {
    const k = severityKey(severity);
    return <Badge variant={variant[k]}>{severityLabel(k)}</Badge>;
}

// Heuristic and experimental findings must look different from confirmed
// problems: they get a dashed outline badge.
export function KindBadge({ classification }) {
    if (classification === 'heuristic') {
        return <Badge variant="outline" className="border-dashed" title="Likely problem, check it first">Likely</Badge>;
    }
    if (classification === 'experimental') {
        return <Badge variant="outline" className="border-dotted" title="Idea worth testing">Idea</Badge>;
    }
    return null;
}

export const severityColor = {
    critical: '#8c1c13',
    high: '#a4210f',
    medium: '#8a5a00',
    low: '#2b4a75',
    info: '#4a5561',
};
