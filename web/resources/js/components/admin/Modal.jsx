import { X } from 'lucide-react';
import { useEffect, useId, useRef } from 'react';

// A popup on the native <dialog>: focus stays inside, and Escape or a click
// on the backdrop closes it. With onSubmit the whole popup is one form, so
// the footer buttons submit it. Mark the field to focus first with
// data-autofocus.
export default function Modal({ open, onClose, title, description, icon: Icon, children, footer, onSubmit, narrow = false, wide = false }) {
    const ref = useRef(null);
    const pressedBackdrop = useRef(false);
    const titleId = useId();
    useEffect(() => {
        const dialog = ref.current;
        if (!dialog) return;
        if (open && !dialog.open) {
            dialog.showModal();
            dialog.querySelector('[data-autofocus]')?.focus();
        }
        if (!open && dialog.open) dialog.close();
    }, [open]);
    const Inner = onSubmit ? 'form' : 'div';

    return (
        <dialog
            ref={ref}
            className={`admin-modal ${narrow ? 'is-narrow' : ''} ${wide ? 'is-wide' : ''}`}
            aria-labelledby={titleId}
            onCancel={(e) => { e.preventDefault(); onClose(); }}
            onMouseDown={(e) => { pressedBackdrop.current = e.target === ref.current; }}
            onClick={(e) => { if (pressedBackdrop.current && e.target === ref.current) onClose(); }}
        >
            <Inner className="admin-modal-inner" onSubmit={onSubmit} noValidate={onSubmit ? true : undefined}>
                <header className="admin-modal-head">
                    {Icon && <span className="grid size-10 shrink-0 place-items-center rounded-xl border border-border bg-muted/60 text-foreground"><Icon size={18} aria-hidden /></span>}
                    <div className="min-w-0 flex-1 pt-0.5">
                        <h2 id={titleId} className="text-[17px] leading-snug font-semibold tracking-tight [overflow-wrap:anywhere]">{title}</h2>
                        {description && <p className="mt-1 text-sm text-muted-foreground">{description}</p>}
                    </div>
                    <button type="button" onClick={onClose} aria-label="Close" className="-mt-1 grid size-9 shrink-0 place-items-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:outline-2 focus-visible:outline-primary">
                        <X size={18} aria-hidden />
                    </button>
                </header>
                <div className="admin-modal-body">{children}</div>
                {footer && <footer className="admin-modal-foot">{footer}</footer>}
            </Inner>
        </dialog>
    );
}
