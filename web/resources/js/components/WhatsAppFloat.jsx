import { usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

// The floating "Chat on WhatsApp" button on the public pages (the owner's ask on 16 Dec 2026), the same one as on
// pastatrade101.com: it opens the business number, where the WhatsApp assistant answers, with a first message ready.
// It steps out of the way while another WhatsApp link is on the screen (the report's quote box has its own), so the
// screen never shows the same action twice, and while a field has focus (typing an address, a phone's keyboard up).
const FIELD = 'input:not([type="hidden"], [type="checkbox"], [type="radio"], [type="submit"], [type="button"]), textarea, select, [contenteditable="true"]';

export default function WhatsAppFloat() {
    const { chat } = usePage().props;
    const link = useRef(null);
    const [otherOnScreen, setOtherOnScreen] = useState(false);
    const [typing, setTyping] = useState(false);

    // Other WhatsApp links come and go with the page (tabs, the quote box), so they are looked for again on changes.
    useEffect(() => {
        if (!chat || !('IntersectionObserver' in window)) return undefined;
        const onScreen = new Set();
        const io = new IntersectionObserver((entries) => {
            for (const e of entries) (e.isIntersecting ? onScreen.add(e.target) : onScreen.delete(e.target));
            setOtherOnScreen(onScreen.size > 0);
        });
        let watched = [];
        const scan = () => {
            const now = [...document.querySelectorAll('a[href^="https://wa.me/"]')].filter((a) => a !== link.current);
            if (now.length === watched.length && now.every((a, i) => a === watched[i])) return;
            watched.forEach((a) => { if (!now.includes(a)) { io.unobserve(a); onScreen.delete(a); } });
            now.forEach((a) => { if (!watched.includes(a)) io.observe(a); });
            watched = now;
            setOtherOnScreen(onScreen.size > 0);
        };
        scan();
        let timer;
        const mo = new MutationObserver(() => { clearTimeout(timer); timer = setTimeout(scan, 150); });
        mo.observe(document.body, { childList: true, subtree: true });
        return () => { clearTimeout(timer); mo.disconnect(); io.disconnect(); };
    }, [chat]);

    useEffect(() => {
        if (!chat) return undefined;
        const isField = (el) => el instanceof Element && el.matches(FIELD);
        const onIn = (e) => { if (isField(e.target)) setTyping(true); };
        // Moving from one field to the next is a focusout then a focusin: look once focus has landed, so it never flickers.
        let timer;
        const onOut = (e) => { if (isField(e.target)) { clearTimeout(timer); timer = setTimeout(() => setTyping(isField(document.activeElement)), 0); } };
        document.addEventListener('focusin', onIn);
        document.addEventListener('focusout', onOut);
        return () => { clearTimeout(timer); document.removeEventListener('focusin', onIn); document.removeEventListener('focusout', onOut); };
    }, [chat]);

    if (!chat) return null;
    const hidden = otherOnScreen || typing;

    return (
        <a
            ref={link}
            className="wa-float no-print"
            href={chat.href}
            target="_blank"
            rel="noopener noreferrer"
            aria-label={`Chat on WhatsApp, ${chat.phone} (opens WhatsApp)`}
            data-hidden={hidden ? '' : undefined}
            inert={hidden ? true : undefined}
        >
            <img src="/whatsapp.svg" alt="" width="32" height="32" />
            <span>Chat on WhatsApp</span>
        </a>
    );
}
