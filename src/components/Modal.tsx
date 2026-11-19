// Modal shell shared by the catalog dialogs (WP-68): scrim, Escape, popover bookkeeping so global
// keyboard handlers stand down, header with a close button, scrolling body, footer.
import { X } from "lucide-react";
import { useEffect, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useUi } from "../stores/uiStore";

export function Modal({ label, icon, title, onClose, width = 560, footer, children, testId }: { label: string; icon?: ReactNode; title: ReactNode; onClose: () => void; width?: number; footer?: ReactNode; children: ReactNode; testId?: string }) {
  useEffect(() => {
    useUi.getState().popoverOpened();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      useUi.getState().popoverClosed();
    };
  }, [onClose]);

  return createPortal(
    <div className="fixed inset-0 z-[70] flex items-center justify-center bg-[var(--scrim)]" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div role="dialog" aria-modal="true" aria-label={label} data-testid={testId} style={{ width }} className="toast-in flex max-h-[86vh] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-[12px] border border-line bg-elevated shadow-[var(--shadow-float)]">
        <header className="flex h-11 shrink-0 items-center justify-between border-b border-line px-4">
          <span className="flex min-w-0 items-center gap-2 truncate text-[13.5px] font-semibold text-fg">
            {icon}
            {title}
          </span>
          <button type="button" aria-label="Close" onClick={onClose} className="focus-ring flex h-6 w-6 items-center justify-center rounded-[5px] text-fg-subtle hover:bg-surface-2 hover:text-fg">
            <X size={14} />
          </button>
        </header>
        <div className="scroll-quiet min-h-0 flex-1 overflow-y-auto p-4">{children}</div>
        {footer && <footer className="flex min-h-12 shrink-0 items-center justify-end gap-2 border-t border-line px-4 py-2">{footer}</footer>}
      </div>
    </div>,
    document.body,
  );
}

export const btnGhost = "focus-ring h-8 rounded-[7px] px-3 text-[12.5px] text-fg-muted hover:bg-surface-2 hover:text-fg disabled:opacity-45";
export const btnOutline = "focus-ring inline-flex h-8 shrink-0 items-center gap-1.5 rounded-[7px] border border-line px-3 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2 disabled:opacity-45";
export const btnPrimary = "focus-ring inline-flex h-8 shrink-0 items-center gap-1.5 rounded-[7px] bg-accent px-3 text-[12.5px] font-medium text-accent-fg hover:bg-accent-hover disabled:opacity-45";
export const inputCls = "focus-ring block h-8 w-full rounded-[6px] border border-line bg-surface-2 px-2 text-[12.5px] text-fg placeholder:text-fg-subtle";
export const labelCls = "block text-[12px] text-fg-muted";
