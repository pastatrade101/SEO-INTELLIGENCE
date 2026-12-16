import { Badge } from '@/components/ui/badge';

// A check's state as the admin lists show it.
export default function CheckStatus({ status, verdict }) {
    if (status === 'running') return <Badge variant="low">Running</Badge>;
    if (status === 'failed') return <Badge variant="high">Failed</Badge>;
    if (status === 'cancelled') return <Badge variant="default">Stopped</Badge>;
    const v = ['Healthy', 'Healthy, with small fixes'].includes(verdict) ? 'ok' : verdict === 'Mostly healthy' ? 'medium' : verdict ? 'high' : 'ok';
    return <Badge variant={v}>{verdict ?? 'Done'}</Badge>;
}

export function DeliveryStatus({ delivery }) {
    if (delivery === 'sent') return <Badge variant="ok">E-mail sent</Badge>;
    if (delivery === 'failed') return <Badge variant="high">E-mail failed</Badge>;
    if (delivery === 'whatsapp') return <Badge variant="ok">WhatsApp</Badge>;
    return <Badge variant="default">E-mail not set up</Badge>;
}
