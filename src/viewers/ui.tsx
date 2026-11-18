import type { ReactNode } from "react";

/** Small icon/text toggle used on the viewers' toolbars (same look as the detail panel's buttons). */
export function ToolButton({ label, active, onClick, children, disabled }: { label: string; active?: boolean; onClick: () => void; children: ReactNode; disabled?: boolean }) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={active}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className={`focus-ring flex h-6 min-w-6 items-center justify-center gap-1 rounded-[5px] px-1.5 text-[11px] transition-colors disabled:opacity-40 ${active ? "bg-accent-soft text-accent" : "text-fg-muted hover:bg-surface-2 hover:text-fg"}`}
    >
      {children}
    </button>
  );
}

export function Notice({ children, tone = "warning" }: { children: ReactNode; tone?: "warning" | "danger" }) {
  return <div className={`rounded-[6px] bg-bg/85 px-2 py-1 text-[11.5px] ${tone === "danger" ? "text-danger" : "text-warning"}`}>{children}</div>;
}
