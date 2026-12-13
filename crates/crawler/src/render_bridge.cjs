// This process runs inside a network-isolated, disposable container. Every
// permitted page request is handed to the Rust crawler over stdin/stdout.
'use strict';
const { spawn } = require('node:child_process');
const readline = require('node:readline');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');

const input = readline.createInterface({ input: process.stdin });
const emit = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
let browser, session, raw, originalUrl, mainDocument = false, nextCommand = 0, nextRequest = 0;
let buffer = '', blocked = 0, requested = 0;
const pending = new Map();
const requests = new Map();
const MAX_REQUESTS = 20;
const MAX_HTML = 3 * 1024 * 1024;
function command(method, params = {}, target) {
    return new Promise((resolve, reject) => {
        const id = ++nextCommand;
        pending.set(id, { resolve, reject });
        browser.stdio[3].write(`${JSON.stringify({ id, method, params, ...(target ? { sessionId: target } : {}) })}\0`);
    });
}
function fail(id, target) {
    return command('Fetch.failRequest', { requestId: id, errorReason: 'BlockedByClient' }, target);
}
function fulfill(id, target, value) {
    return command('Fetch.fulfillRequest', {
        requestId: id, responseCode: value.status, responseHeaders: value.headers || [], body: value.body || '',
    }, target);
}
async function paused(message) {
    const { requestId, request, resourceType } = message.params;
    const target = message.sessionId;
    if (!mainDocument && resourceType === 'Document' && request.url === originalUrl && request.method === 'GET') {
        mainDocument = true;
        return fulfill(requestId, target, raw);
    }
    // Scripts and GET data can affect the DOM. No uploads, forms, frame
    // navigations, images, media, WebSockets, service workers or other hosts.
    if (!['Script', 'Fetch', 'XHR'].includes(resourceType) || request.method !== 'GET' || requested >= MAX_REQUESTS) {
        blocked++;
        return fail(requestId, target);
    }
    requested++;
    const id = ++nextRequest;
    requests.set(id, { requestId, target });
    emit({ type: 'request', id, url: request.url });
}
function onProtocol(chunk) {
    buffer += chunk.toString('utf8');
    let end;
    while ((end = buffer.indexOf('\0')) !== -1) {
        const msg = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        if (msg.id && pending.has(msg.id)) {
            const p = pending.get(msg.id); pending.delete(msg.id);
            if (msg.error) p.reject(new Error(msg.error.message)); else p.resolve(msg.result || {});
        } else if (msg.method === 'Fetch.requestPaused') {
            paused(msg).catch(() => { blocked++; });
        }
    }
}
async function start(init) {
    originalUrl = init.url;
    raw = { status: 200, headers: [{ name: 'Content-Type', value: 'text/html; charset=utf-8' }, ...(init.csp ? [{ name: 'Content-Security-Policy', value: init.csp }] : [])], body: init.body };
    const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'seo-render-'));
    browser = spawn('/usr/bin/chromium', [
        '--headless=new', '--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage',
        '--disable-background-networking', '--disable-extensions', '--disable-sync', '--disable-quic',
        '--no-first-run', '--no-default-browser-check', '--disable-features=ServiceWorker',
        '--remote-debugging-pipe', `--user-data-dir=${profile}`, 'about:blank',
    ], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
    browser.stdio[4].on('data', onProtocol);
    browser.on('exit', () => process.exit(1));
    const target = await command('Target.createTarget', { url: 'about:blank' });
    session = (await command('Target.attachToTarget', { targetId: target.targetId, flatten: true })).sessionId;
    await command('Page.enable', {}, session);
    await command('Fetch.enable', { patterns: [{ urlPattern: '*' }] }, session);
    await command('Page.navigate', { url: originalUrl }, session);
    await new Promise((resolve) => setTimeout(resolve, 3500));
    const result = await command('Runtime.evaluate', {
        expression: `document.documentElement ? document.documentElement.outerHTML.slice(0, ${MAX_HTML + 1}) : ''`,
        returnByValue: true,
    }, session);
    const html = result.result?.value || '';
    if (!mainDocument || !html || html.length > MAX_HTML) throw new Error('Rendered document unavailable or too large');
    await new Promise((resolve) => process.stdout.write(`${JSON.stringify({ type: 'result', html, requested, blocked: blocked + requests.size })}\n`, resolve));
    browser.kill('SIGTERM');
    process.exit(0);
}
input.on('line', (line) => {
    let message;
    try { message = JSON.parse(line); } catch { return; }
    if (message.type === 'init') start(message).catch(() => { emit({ type: 'error', message: 'Browser rendering failed' }); if (browser) browser.kill(); process.exit(1); });
    if (message.type === 'response') {
        const request = requests.get(message.id);
        if (!request) return;
        requests.delete(message.id);
        if (message.status) fulfill(request.requestId, request.target, message).catch(() => {});
        else { blocked++; fail(request.requestId, request.target).catch(() => {}); }
    }
});

// If the host cancels or the CLI disconnects, terminate the container's
// browser as well. A hard deadline also prevents orphaned busy pages.
input.on('close', () => { if (browser) browser.kill('SIGTERM'); process.exit(1); });
setTimeout(() => { if (browser) browser.kill('SIGTERM'); process.exit(1); }, 40000).unref();
