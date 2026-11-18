import { Download, Link2, X } from "lucide-react";
import { copyPaths } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { formatCount } from "../lib/format";
import { useSelection } from "../stores/selectionStore";

/** Floating bar shown while several assets are selected. */
export function MultiSelectionToolbar() {
  const count = useSelection((s) => s.selected.size);
  if (count < 2) return null;
  return (
    <div className="pointer-events-none absolute inset-x-0 bottom-4 z-20 flex justify-center">
      <div role="toolbar" aria-label="Selection actions" className="toast-in pointer-events-auto flex h-10 items-center gap-1 rounded-[10px] border border-line bg-elevated pr-1 pl-3 shadow-[var(--shadow-float)]">
        <span className="text-[12.5px] font-semibold text-fg tnum">{formatCount(count)} selected</span>
        <span className="mx-2 h-5 w-px bg-line" />
        <button type="button" onClick={() => void copyPaths(useSelection.getState().ids())} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] px-2.5 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2">
          <Link2 size={14} className="text-fg-muted" /> Copy paths
        </button>
        <button type="button" onClick={() => useDialogs.getState().openImport(useSelection.getState().ids())} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] px-2.5 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2">
          <Download size={14} className="text-fg-muted" /> Import…
        </button>
        <button type="button" aria-label="Clear selection" title="Clear selection (Esc)" onClick={() => useSelection.getState().clear()} className="focus-ring flex h-8 w-8 items-center justify-center rounded-[7px] text-fg-subtle transition-colors hover:bg-surface-2 hover:text-fg">
          <X size={14} />
        </button>
      </div>
    </div>
  );
}
