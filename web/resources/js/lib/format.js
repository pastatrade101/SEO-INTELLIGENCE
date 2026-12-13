// Display helpers shared by the pages. They mirror App\Support\ReportView so
// the React pages word things the same way as the engine's exports.

export const SEVERITY = {
    critical: 'Urgent',
    high: 'Serious',
    medium: 'Moderate',
    low: 'Minor',
    info: 'Note',
};
export const SEVERITY_ORDER = ['critical', 'high', 'medium', 'low', 'info'];

export const severityLabel = (s) => SEVERITY[s] ?? 'Note';
export const severityKey = (s) => (s in SEVERITY ? s : 'info');

export const effortLabel = (e) =>
    ({ low: 'Quick fix', medium: 'Some work', high: 'Bigger job' })[e] ?? capitalise(e);

export const kindLabel = (c) =>
    ({
        error: 'Confirmed problem',
        best_practice: 'Recommended practice',
        heuristic: 'Likely problem, check it first',
        experimental: 'Idea worth testing',
    })[c] ?? capitalise(String(c ?? '').replaceAll('_', ' '));

export const statusClassLabel = (key) =>
    ({
        '2xx': 'Loaded fine',
        '3xx': 'Redirected elsewhere',
        '4xx': 'Not found or refused',
        '5xx': 'Server error',
        failed: 'No answer',
    })[key] ?? key;

export const changeLabel = (k) => ({ opened: 'New', resolved: 'Fixed', regressed: 'Came back' })[k] ?? capitalise(k);

export function capitalise(s) {
    s = String(s ?? '');
    return s.charAt(0).toUpperCase() + s.slice(1);
}

const nf = new Intl.NumberFormat('en-GB');
export const num = (n) => (n === null || n === undefined ? '–' : nf.format(n));

export const plural = (n, one, many) => `${num(n)} ${n === 1 ? one : many}`;

export function seconds(ms) {
    if (ms === null || ms === undefined) return '–';
    return ms < 10000 ? `${(ms / 1000).toFixed(2)} s` : `${(ms / 1000).toFixed(1)} s`;
}

export function duration(s) {
    if (s === null || s === undefined) return null;
    if (s < 60) return `${s} seconds`;
    if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60} s`;
    return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
}

export function dateTime(iso) {
    if (!iso) return '–';
    return new Date(iso).toLocaleString('en-GB', {
        day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit', timeZoneName: 'short',
    });
}

export function shortDate(iso) {
    if (!iso) return '–';
    return new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
}

export function ago(iso) {
    if (!iso) return '–';
    const s = Math.round((Date.now() - new Date(iso).getTime()) / 1000);
    if (s < 60) return 'just now';
    if (s < 3600) return `${Math.floor(s / 60)} min ago`;
    if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
    return `${Math.floor(s / 86400)} days ago`;
}

/**
 * What to show for a URL: the path for pages of the checked site
 * ("/blog/post"), host and path for other sites.
 */
export function path(url, host) {
    if (url === null || url === undefined) return 'Whole site';
    const m = String(url).trim().match(/^https?:\/\/([^/?#]+)(.*)$/i);
    if (!m) return String(url);
    let rest = m[2] === '' ? '/' : m[2];
    if (rest[0] !== '/') rest = `/${rest}`;
    const bare = (h) => String(h).toLowerCase().replace(/^www\./, '');
    return bare(m[1]) === bare(host ?? '') ? rest : m[1] + rest;
}

/**
 * Crawled URLs are untrusted: only http(s) addresses become links, so a
 * javascript: or data: URL found on a site can never run here.
 */
export function safeHref(url) {
    try {
        const u = new URL(url);
        return u.protocol === 'http:' || u.protocol === 'https:' ? u.href : null;
    } catch {
        return null;
    }
}
