import { startProgress } from './progress';

const progress = document.querySelector('[data-progress]');
if (progress) startProgress(progress);

// Show that the check is starting while the server looks the site up.
const form = document.querySelector('[data-scan-form]');
form?.addEventListener('submit', () => {
    const button = form.querySelector('[data-submit]');
    button.disabled = true;
    button.textContent = 'Looking up the site…';
});

document.querySelector('[data-print]')?.addEventListener('click', () => window.print());
