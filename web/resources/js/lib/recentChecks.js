// The visitor's own recent checks, kept only in this browser (localStorage).
// The app is public, so the server never lists checks across visitors.

const KEY = 'seo-check:recent';
const MAX = 12;
const HOUR = 3600 * 1000;

function read() {
    try {
        const list = JSON.parse(window.localStorage.getItem(KEY) ?? '[]');
        return Array.isArray(list) ? list.filter((item) => item && item.id && item.url) : [];
    } catch {
        return [];
    }
}

/**
 * The server deletes a check keepHours after it finishes. A check whose end
 * this browser never saw counts from its start, with two hours for the
 * longest check and its analysis.
 */
function deleted(item, keepHours, now) {
    if (!keepHours) return false;
    if (item.delete_after) return Date.parse(item.delete_after) <= now;
    const started = Date.parse(item.created_at ?? '');
    return Number.isFinite(started) && started + (keepHours + 2) * HOUR <= now;
}

/** The list without checks the server has deleted; those are dropped from storage too. */
export function loadRecent(keepHours = 0) {
    const list = read();
    const now = Date.now();
    const kept = list.filter((item) => !deleted(item, keepHours, now));
    if (kept.length !== list.length) {
        try {
            window.localStorage.setItem(KEY, JSON.stringify(kept));
        } catch {
            // The list is a convenience only.
        }
    }
    return kept;
}

/** Adds or updates one check (matched by id), newest first. */
export function rememberCheck(entry) {
    if (!entry?.id) return;
    try {
        const list = read();
        const others = list.filter((item) => item.id !== entry.id);
        const previous = list.find((item) => item.id === entry.id) ?? {};
        const next = [{ ...previous, ...entry }, ...others].slice(0, MAX);
        window.localStorage.setItem(KEY, JSON.stringify(next));
    } catch {
        // Private mode or storage full: the list is a convenience only.
    }
}

/** Drops one check, e.g. one the server has deleted. */
export function forgetCheck(id) {
    try {
        window.localStorage.setItem(KEY, JSON.stringify(read().filter((item) => item.id !== id)));
    } catch {
        // The list is a convenience only.
    }
}

export function forgetChecks() {
    try {
        window.localStorage.removeItem(KEY);
    } catch {
        // Nothing to do.
    }
}
