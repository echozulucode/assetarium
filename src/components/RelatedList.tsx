// Related assets in the detail panel (WP-64): family, kit and rig (assets that share the skeleton,
// so their clips play on this model). Clicking one searches for it.
import { ChevronRight } from "lucide-react";
import type { RelatedResponse } from "../api/types";
import { useDetail } from "../stores/detailStore";
import { useSearch } from "../stores/searchStore";
import { KindIcon } from "./KindIcon";
import { clipText, clipTitle } from "../lib/format";

const MODES: { id: RelatedResponse["mode"]; label: string; title: string }[] = [
  { id: "family", label: "Family", title: "Variants of the same item" },
  { id: "kit", label: "Kit", title: "Members of the same kit" },
  { id: "rig", label: "Rig", title: "Assets with the same skeleton (their clips play on this one)" },
];

const EMPTY: Record<RelatedResponse["mode"], string> = {
  family: "No variants found.",
  kit: "Not in a kit.",
  subpack: "Nothing else in this sub-pack.",
  rig: "No other asset shares this rig (or the pack is not analyzed yet).",
};

export function RelatedList() {
  const related = useDetail((s) => s.related);
  const mode = useDetail((s) => s.relatedMode);
  const loading = useDetail((s) => s.relatedLoading);
  const total = typeof related?.total === "number" ? related.total : (related?.related.length ?? 0);
  return (
    <section className="mt-5" data-related-mode={mode} data-related-count={related?.related.length ?? 0}>
      <div className="mb-1.5 flex items-center justify-between">
        <h3 className="text-[11.5px] font-semibold tracking-wide text-fg-subtle uppercase">
          Related{related && total > 0 ? <span className="ml-1 font-normal normal-case">{total}</span> : null}
        </h3>
        <div role="radiogroup" aria-label="Related by" className="flex rounded-[6px] bg-surface-2 p-0.5">
          {MODES.map((m) => (
            <button key={m.id} type="button" role="radio" title={m.title} aria-checked={mode === m.id} onClick={() => useDetail.getState().setRelatedMode(m.id)} className={["focus-ring h-5 rounded-[5px] px-2 text-[11px] font-medium transition-colors", mode === m.id ? "bg-surface text-fg" : "text-fg-subtle hover:text-fg"].join(" ")}>
              {m.label}
            </button>
          ))}
        </div>
      </div>
      {loading && !related ? (
        <div className="skeleton h-8 rounded bg-tile" />
      ) : related && related.related.length > 0 ? (
        <ul className="overflow-hidden rounded-[8px] border border-line">
          {related.related.map((r) => (
            <li key={r.id} className="border-b border-line last:border-b-0">
              <button
                type="button"
                onClick={() => {
                  const s = useSearch.getState();
                  s.setQuery(r.name);
                  void s.runNow();
                }}
                title={clipTitle(`Search for ${clipText(r.name, 900)}${typeof r.why === "string" ? ` (${clipText(r.why, 100)})` : ""}`)}
                className="focus-ring flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-surface-2"
              >
                <KindIcon kind={r.kind} size={12} className="shrink-0 text-fg-subtle" />
                <span className="min-w-0 flex-1 truncate text-[12.5px] text-fg">{clipText(r.name)}</span>
                <span className="shrink-0 text-[11px] text-fg-subtle">{r.formats.slice(0, 2).join(" ")}</span>
                <ChevronRight size={12} className="shrink-0 text-fg-subtle" />
              </button>
            </li>
          ))}
          {total > related.related.length && <li className="px-2.5 py-1 text-[11.5px] text-fg-subtle">and {total - related.related.length} more</li>}
        </ul>
      ) : (
        <div className="text-[12px] text-fg-subtle">{EMPTY[mode]}</div>
      )}
    </section>
  );
}
