import { clipText } from "../lib/format";
import { X } from "lucide-react";
import { activeChips, groupLabel, removeChip } from "../lib/filters";
import { useSearch } from "../stores/searchStore";

/** Active filters above the gallery, removable one by one. */
export function FilterChips() {
  const filters = useSearch((s) => s.filters);
  const chips = activeChips(filters);
  if (chips.length === 0) return null;
  return (
    <div className="flex min-h-[36px] shrink-0 flex-wrap items-center gap-1.5 border-b border-line bg-surface px-3 py-1.5" aria-label="Active filters">
      {chips.map((c) => (
        <span key={`${c.group}:${c.value}`} className="flex h-6 items-center gap-1 rounded-full bg-accent-soft pr-0.5 pl-2.5 text-[12px] text-fg" title={groupLabel(c.group)}>
          <span className="max-w-[240px] truncate">{clipText(c.label, 128)}</span>
          <button
            type="button"
            aria-label={`Remove filter ${c.label}`}
            onClick={() => useSearch.getState().setFilters(removeChip(filters, c))}
            className="focus-ring flex h-5 w-5 items-center justify-center rounded-full text-fg-muted transition-colors hover:bg-accent-soft hover:text-fg"
          >
            <X size={11} />
          </button>
        </span>
      ))}
      <button type="button" onClick={() => useSearch.getState().setFilters({})} className="focus-ring ml-1 rounded-[5px] px-1.5 text-[12px] text-fg-muted transition-colors hover:text-fg">
        Clear all
      </button>
    </div>
  );
}
