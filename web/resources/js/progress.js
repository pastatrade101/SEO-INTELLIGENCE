// Live progress for one check: asks the server for the crawl's state every
// few seconds and updates the bar, the steps and the live feed. The bar
// never moves backwards, even when the crawler finds more pages.

export function startProgress(root) {
    const statusUrl = root.dataset.statusUrl;
    const pollMs = Math.max(800, Number(root.dataset.poll || 1.5) * 1000);
    const $ = (sel) => root.querySelector(sel);
    const fill = $('[data-fill]');
    const track = $('[data-track]');
    const pct = $('[data-pct]');
    const headline = $('[data-headline]');
    const feed = $('[data-feed]');
    const errorBox = $('[data-error]');
    let shown = 0;
    let failures = 0;
    let timer = null;
    const seen = new Set();

    let firstPaint = true;
    const setPercent = (p) => {
        shown = Math.max(shown, Math.min(100, p));
        if (firstPaint) {
            // Show where the check already is without animating from zero.
            root.classList.add('no-anim');
            requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove('no-anim')));
            firstPaint = false;
        }
        fill.style.width = `${shown}%`;
        pct.textContent = `${shown}%`;
        track.setAttribute('aria-valuenow', String(shown));
    };

    const render = (s) => {
        setPercent(s.percent);
        headline.textContent = s.headline;
        for (const step of s.steps) {
            const li = root.querySelector(`[data-step="${step.key}"]`);
            if (!li) continue;
            li.dataset.state = s.state === 'running' || s.state === 'done' ? step.state : step.state === 'current' ? 'todo' : step.state;
            li.querySelector('[data-detail]').textContent = step.detail || '';
        }
        for (const [k, v] of Object.entries(s.counts)) {
            const el = root.querySelector(`[data-count="${k}"]`);
            if (el) el.textContent = Number(v).toLocaleString();
        }
        if (s.recent && s.recent.length) {
            const current = new Set(s.checking_now || []);
            feed.replaceChildren(...s.recent.slice(0, 10).map((path) => {
                const li = document.createElement('li');
                li.textContent = (current.has(path) ? 'Checking ' : 'Checked ') + path;
                li.title = path;
                if (!seen.has(path)) li.classList.add('is-new');
                seen.add(path);
                return li;
            }));
        }
    };

    const finish = (s) => {
        root.querySelector('[data-cancel]')?.setAttribute('hidden', '');
        if (s.state === 'done') {
            root.classList.add('is-finished');
            setTimeout(() => { window.location.href = s.results_url; }, 900);
            return;
        }
        root.classList.add('is-stopped');
        root.querySelector('[data-new]')?.removeAttribute('hidden');
        root.querySelector('[data-again]')?.removeAttribute('hidden');
        if (s.error) {
            errorBox.textContent = s.error;
            errorBox.hidden = false;
        }
    };

    const tick = async () => {
        try {
            const res = await fetch(statusUrl, { headers: { Accept: 'application/json' } });
            const s = await res.json();
            if (!res.ok) throw new Error(s.error || `Server answered ${res.status}`);
            failures = 0;
            errorBox.hidden = true;
            render(s);
            if (s.state === 'running' || s.state === 'paused') {
                timer = setTimeout(tick, pollMs);
            } else {
                finish(s);
            }
        } catch (e) {
            failures += 1;
            errorBox.textContent = `Lost contact with the checker (${e.message}). Retrying…`;
            errorBox.hidden = false;
            timer = setTimeout(tick, Math.min(15000, pollMs * 2 ** failures));
        }
    };

    document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible' && timer) {
            clearTimeout(timer);
            tick();
        }
    });
    tick();
}
