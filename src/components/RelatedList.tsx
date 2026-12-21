// Related assets in the detail panel (WP-64): family, kit and rig (assets that share the skeleton,
// so their clips play on this model). Clicking one searches for it. WP-71U: in rig mode each row
// says exact or compatible and, for compatible, which joints are missing on which side (§19.24.2).
import { ChevronRight } from "lucide-react";
import type { RelatedResponse, RigMatch } from "../api/types";
import { useDetail } from "../stores/detailStore";
import { useSearch } from "../stores/searchStore";
import { KindIcon } from "./KindIcon";
import { clipText, clipTitle } from "../lib/format";
import { useUi } from "../stores/uiStore";

const MODES: { id: RelatedResponse["mode"]; label: string; title: string }[] = [
  { id: "family", label: "Family", title: "Variants of the same item" },
  { id: "kit", label: "Kit", title: "Members of the same kit" },
  { id: "rig", label: "Rig", title: "Assets with the same skeleton, or a compatible one with extra joints (their clips play on this one)" },
];

const EMPTY: Record<RelatedResponse["mode"], string> = {
  family: "No variants found.",
  kit: "Not in a kit.",
  subpack: "Nothing else in this sub-pack.",
  rig: "No other asset has this rig or a compatible one (or the pack is not analyzed yet).",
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
                onContextMenu={(e) => {
                  // The asset's own actions (contract v5 §19.27.5).
                  e.preventDefault();
                  useUi.getState().openAssetMenu({ x: e.clientX, y: e.clientY, ids: [r.id], primary: r.id });
                }}
                title={clipTitle(`Search for ${clipText(r.name, 900)}${typeof r.why === "string" ? ` (${clipText(r.why, 100)})` : ""}`)}
                className="focus-ring flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-surface-2"
              >
                <KindIcon kind={r.kind} size={12} className="shrink-0 text-fg-subtle" />
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-1.5">
                    <span className="min-w-0 truncate text-[12.5px] text-fg">{clipText(r.name)}</span>
                    {mode === "rig" && r.rig && <RelationBadge m={r.rig} />}
                  </span>
                  {mode === "rig" && r.rig?.relation === "compatible" && <MissingLine m={r.rig} />}
                </span>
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

function RelationBadge({ m }: { m: RigMatch }) {
  const compatible = m.relation === "compatible";
  return (
    <span data-relation={m.relation} className={["shrink-0 rounded-[4px] px-1 text-[10px] font-semibold tracking-wide uppercase", compatible ? "bg-[color-mix(in_srgb,var(--warning)_16%,transparent)] text-warning" : "bg-[color-mix(in_srgb,var(--success)_16%,transparent)] text-success"].join(" ")}>
      {compatible ? "compatible" : "exact"}
    </span>
  );
}

/** Untrusted joint names, clipped; at most 4 spelled out. */
function MissingLine({ m }: { m: RigMatch }) {
  const [label, names] = m.missingHere.length ? ["missing here", m.missingHere] : ["missing there", m.missingThere];
  if (names.length === 0) return null;
  const shown = names.slice(0, 4).map((n) => clipText(n, 64));
  const more = names.length - shown.length;
  return (
    <span className="block text-[11px] break-words text-fg-subtle" data-testid="related-missing">
      {label}: <span className="font-mono">{shown.join(", ")}</span>
      {more > 0 || m.missingTruncated ? ` +${Math.max(more, 0)} more` : ""}
    </span>
  );
}
