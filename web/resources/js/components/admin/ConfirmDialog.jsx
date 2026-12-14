import { useEffect, useRef } from 'react';
import { Button } from '@/components/ui/button';

// A modal yes/no question on the native <dialog>: focus stays inside and
// Escape cancels.
export default function ConfirmDialog({ open, title, children, confirmLabel, busy = false, onConfirm, onCancel }) {
    const ref = useRef(null);
    useEffect(() => {
        const dialog = ref.current;
        if (!dialog) return;
        if (open && !dialog.open) dialog.showModal();
        if (!open && dialog.open) dialog.close();
    }, [open]);

    return (
        <dialog ref={ref} className="quote-dialog max-w-md" aria-labelledby="confirm-title" onCancel={(e) => { e.preventDefault(); onCancel(); }}>
            <div className="p-6">
                <h2 id="confirm-title" className="text-lg font-semibold">{title}</h2>
                <div className="mt-2 text-sm text-muted-foreground">{children}</div>
                <div className="mt-6 flex justify-end gap-2">
                    <Button variant="outline" onClick={onCancel} disabled={busy} autoFocus>Cancel</Button>
                    <Button variant="destructive" onClick={onConfirm} disabled={busy}>{confirmLabel}</Button>
                </div>
            </div>
        </dialog>
    );
}
