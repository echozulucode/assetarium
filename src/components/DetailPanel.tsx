import { Bone, Check, Copy, Download, FolderSearch, Hand, Layers, Link2, ListTree, Package, Play, X } from "lucide-react";
import { useEffect } from "react";
import type { AssetView, RigMatch, RigSummary } from "../api/types";
import { backend } from "../app/backendRef";
import { copyPaths, copyText, revealAsset } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { DISPLAY_MAX, clipText, clipTitle, formatBytes, formatCount, modKey } from "../lib/format";
import { useDetail } from "../stores/detailStore";
import { sortFormats } from "../stores/hiddenFormats";
import { cardCache } from "../stores/cardCache";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { categoryProvisional } from "../app/tagEdits";
import { KindIcon } from "./KindIcon";
import { RelatedList } from "./RelatedList";
import { TagEditor } from "./TagEditor";
import { ViewerSlot } from "./ViewerSlot";

export function DetailPanel() {
  const open = useUi((s) => s.detailOpen);
  const primary = useSelection((s) => s.primary);
  const count = useSelection((s) => s.selected.size);
  const id = count > 0 ? primary : null;
  // A closed panel loads nothing (WP-66): the view is fetched when the panel opens.
  useEffect(() => {
    useDetail.getState().show(open && count === 1 ? id : null);
  }, [id, count, open]);
  if (!open) return null;
  return (
    <aside aria-label="Details" className="flex h-full w-[340px] shrink-0 flex-col border-l border-line bg-surface">
      <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3">
        <span className="text-[12px] font-semibold tracking-wide text-fg-muted uppercase">Details</span>
        <button type="button" aria-label="Close details" onClick={() => useUi.getState().setDetailOpen(false)} className="focus-ring flex h-6 w-6 items-center justify-center rounded-[5px] text-fg-subtle transition-colors hover:bg-surface-2 hover:text-fg">
          <X size={14} />
        </button>
      </div>
      <div className="scroll-quiet min-h-0 flex-1 overflow-y-auto">{count === 0 ? <Nothing /> : count === 1 ? <Single /> : <Multi count={count} />}</div>
    </aside>
  );
}

function Nothing() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-2 px-8 text-center">
      <Package size={26} strokeWidth={1.5} className="text-fg-subtle" />
      <div className="text-[13px] font-medium text-fg-muted">Select an asset</div>
      <p className="text-[12px] leading-relaxed text-fg-subtle">Click a card, or move with the arrow keys. Shift and {modKey} extend the selection.</p>
    </div>
  );
}

function Multi({ count }: { count: number }) {
  const ids = [...useSelection.getState().selected];
  const first = ids.slice(0, 10).map((id) => cardCache.byId(id));
  return (
    <div className="p-3">
      <div className="text-[15px] font-semibold text-fg">{formatCount(count)} assets selected</div>
      <ul className="mt-2 divide-y divide-line overflow-hidden rounded-[8px] border border-line">
        {first.map((c, i) => (
          <li key={c?.id ?? i} className="flex items-center gap-2 px-2.5 py-1.5 text-[12.5px]">
            {c && <KindIcon kind={c.kind} media={c.media} size={13} className="shrink-0 text-fg-subtle" />}
            <span className="min-w-0 flex-1 truncate text-fg">{c ? clipText(c.name) : "…"}</span>
            <span className="max-w-[40%] shrink-0 truncate text-[11px] text-fg-subtle">{clipText(c?.pack, 64)}</span>
          </li>
        ))}
      </ul>
      {count > first.length && <div className="mt-1.5 text-[12px] text-fg-subtle">and {formatCount(count - first.length)} more</div>}
      <Actions ids={ids} />
      <TagEditor ids={ids} />
    </div>
  );
}

function Single() {
  const view = useDetail((s) => s.view);
  const loading = useDetail((s) => s.loading);
  const error = useDetail((s) => s.error);
  const wanted = useSelection((s) => s.primary);
  if (error) return <div className="p-4 text-[12.5px] text-danger">{error}</div>;
  if (!view) return <Skeleton />;
  return (
    // Dim only a load that lasts (the delay): quick switches repaint nothing (WP-66).
    <div className={`p-3 ${loading || view.detail.id !== wanted ? "opacity-60 transition-opacity delay-150 duration-150" : ""}`} data-detail-id={view.detail.id}>
      <ViewerSlot view={view} />
      <Header view={view} />
      <Actions ids={[view.detail.id]} view={view} />
      <Properties view={view} />
      {view.detail.rig && <RigBlock rig={view.detail.rig} />}
      <Files view={view} />
      <TagEditor ids={[view.detail.id]} tags={view.detail.tags} category={view.detail.category ?? null} kind={view.detail.kind} />
      {view.detail.kits.length > 0 && (
        <Block title="Kits">
          <div className="flex flex-wrap gap-1.5">
            {view.detail.kits.map((k) => (
              <span key={k.kit} className="flex items-center gap-1.5 rounded-[6px] bg-surface-2 px-2 py-1 text-[12px] text-fg-muted">
                <Layers size={12} /> {clipText(k.kit, 64)} <span className="text-fg-subtle">· {clipText(k.role, 64)}</span>
              </span>
            ))}
          </div>
        </Block>
      )}
      <Analysis view={view} />
      <RelatedList />
    </div>
  );
}

function Skeleton() {
  return (
    <div className="p-3">
      <div className="skeleton aspect-[4/3] w-full rounded-[10px] bg-tile" />
      <div className="skeleton mt-4 h-4 w-2/3 rounded bg-tile" />
      <div className="skeleton mt-2 h-3 w-1/2 rounded bg-tile" />
      <div className="skeleton mt-6 h-3 w-full rounded bg-tile" />
      <div className="skeleton mt-2 h-3 w-5/6 rounded bg-tile" />
    </div>
  );
}

function Header({ view }: { view: AssetView }) {
  const d = view.detail;
  return (
    <div
      className="mt-3"
      onContextMenu={(e) => {
        // Selected text keeps its Copy menu; otherwise the asset's actions (§19.27.5).
        if (window.getSelection()?.toString().trim()) return;
        e.preventDefault();
        useUi.getState().openAssetMenu({ x: e.clientX, y: e.clientY, ids: [d.id], primary: d.id });
      }}
    >
      <h2 className="font-[family-name:var(--font-display)] text-[16px] leading-tight font-semibold [overflow-wrap:anywhere] text-fg select-text" title={d.name.length > DISPLAY_MAX ? clipTitle(d.name) : undefined}>
        {clipText(d.name)}
      </h2>
      <button type="button" onClick={() => void copyText(d.handle, "handle")} title="Copy handle" className="focus-ring group mt-1 flex max-w-full items-center gap-1.5 rounded-[5px] text-left text-[11.5px] text-fg-subtle transition-colors hover:text-fg">
        <span className="truncate font-mono">{clipText(d.handle)}</span>
        <Copy size={11} className="shrink-0 opacity-0 transition-opacity group-hover:opacity-100" />
      </button>
      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        <Pill>
          <KindIcon kind={d.kind} media={d.media} size={12} /> {d.kind}
        </Pill>
        {d.category && <Pill tone={categoryProvisional(d.category, d.tags) ? "provisional" : undefined}>{clipText(d.category, 64)}</Pill>}
        {d.status !== "active" && <Pill tone="warning">{d.status}</Pill>}
        {!view.available && <Pill tone="warning">pack offline</Pill>}
        {view.viewer.rig && (
          <Pill>
            <Bone size={11} /> rigged
          </Pill>
        )}
        {view.viewer.clips.length > 0 && (
          <Pill>
            <Play size={10} /> {view.viewer.clips.length} clips
          </Pill>
        )}
      </div>
    </div>
  );
}

function Pill({ children, tone }: { children: React.ReactNode; tone?: "warning" | "provisional" }) {
  const cls = tone === "warning" ? "bg-[color-mix(in_srgb,var(--warning)_16%,transparent)] text-warning" : tone === "provisional" ? "border border-dashed border-warning text-fg-muted" : "bg-surface-2 text-fg-muted";
  return (
    <span title={tone === "provisional" ? "Provisional category" : undefined} className={`flex h-[22px] items-center gap-1 rounded-full px-2 text-[11.5px] ${cls}`}>
      {children}
    </span>
  );
}

function Actions({ ids, view }: { ids: string[]; view?: AssetView }) {
  const desktop = backend().kind === "tauri";
  const primary = ids[0];
  return (
    <div className="mt-3">
      <div className="flex flex-wrap gap-1.5">
        <ActionButton icon={<Link2 size={13} />} label="Copy path" onClick={() => void copyPaths(ids)} />
        <ActionButton icon={<FolderSearch size={13} />} label="Reveal" disabled={!desktop || ids.length !== 1} title={desktop ? "Show in Explorer" : "Available in the desktop app"} onClick={() => void revealAsset(primary)} />
        <ActionButton icon={<Download size={13} />} label="Import…" onClick={() => useDialogs.getState().openImport(ids)} />
      </div>
      {desktop && (
        <div className="mt-2 flex items-center gap-1.5 text-[11.5px] text-fg-subtle">
          <Hand size={12} /> Drag {view ? "the card" : "the selection"} into a folder or the engine's file dock
        </div>
      )}
    </div>
  );
}

function ActionButton({ icon, label, onClick, disabled, title }: { icon: React.ReactNode; label: string; onClick: (e: React.MouseEvent<HTMLButtonElement>) => void; disabled?: boolean; title?: string }) {
  return (
    <button type="button" disabled={disabled} title={title} onClick={onClick} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] border border-line bg-surface-2 px-2.5 text-[12.5px] font-medium text-fg transition-colors hover:bg-tile-hover disabled:cursor-not-allowed disabled:opacity-45">
      <span className="text-fg-muted">{icon}</span>
      {label}
    </button>
  );
}

/** A path whose folder part shrinks first; the file name always stays visible. */
function PathText({ path }: { path: string }) {
  const i = path.lastIndexOf("/");
  return (
    <span className="flex min-w-0 flex-1 overflow-hidden font-mono text-[11.5px] select-text" title={clipTitle(path)}>
      {i > 0 && <span className="min-w-0 truncate text-fg-subtle">{clipText(path.slice(0, i + 1))}</span>}
      {/* D5: a long file name truncates instead of running under the size column. */}
      <span className="max-w-full min-w-0 shrink-0 truncate text-fg-muted">{clipText(path.slice(i + 1))}</span>
    </span>
  );
}

function Block({ title, children, aside }: { title: string; children: React.ReactNode; aside?: React.ReactNode }) {
  return (
    <section className="mt-5">
      <div className="mb-1.5 flex items-center justify-between">
        <h3 className="text-[11.5px] font-semibold tracking-wide text-fg-subtle uppercase">{title}</h3>
        {aside}
      </div>
      {children}
    </section>
  );
}

function Properties({ view }: { view: AssetView }) {
  const d = view.detail;
  const rows: [string, string | undefined][] = [
    ["Pack", d.pack],
    ["Sub-pack", d.subpack],
    // §19.24.4: say so instead of leaving the row out.
    ["License", d.license ?? "not recorded"],
    ["First seen", d.firstSeen?.slice(0, 10)],
    ["Last seen", d.lastSeen?.slice(0, 10)],
  ];
  return (
    <Block title="Properties">
      <dl className="grid grid-cols-[88px_1fr] gap-x-3 gap-y-1 text-[12.5px]">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-fg-subtle">{k}</dt>
              <dd className={`truncate select-text ${k === "License" && !d.license ? "text-warning" : "text-fg"}`} title={clipTitle(v)}>
                {clipText(v)}
              </dd>
            </div>
          ))}
      </dl>
    </Block>
  );
}

function Files({ view }: { view: AssetView }) {
  const d = view.detail;
  const companions = Object.entries(d.companions);
  // Chips alphabetical (§19.25.6); `d.reps` keeps preference order for the viewer.
  const reps = sortFormats(d.reps, (r) => r.format);
  return (
    <Block title="Files" aside={<span className="text-[11.5px] text-fg-subtle">{d.reps.length} format{d.reps.length === 1 ? "" : "s"}</span>}>
      <ul className="divide-y divide-line overflow-hidden rounded-[8px] border border-line">
        {reps.map((r) => (
          <li key={r.format} className="group flex items-center gap-2 px-2.5 py-1.5" data-format={r.format}>
            <span className="w-[38px] shrink-0 rounded-[4px] bg-surface-2 py-px text-center text-[10.5px] font-semibold tracking-wide text-fg-muted uppercase">{r.format}</span>
            <PathText path={r.path} />
            <span className="shrink-0 text-[11px] text-fg-subtle tnum">{r.size !== undefined ? formatBytes(r.size) : ""}</span>
            <button type="button" aria-label={`Copy ${r.format} path`} title="Copy path" onClick={() => void copyPaths([d.id], r.format)} className="focus-ring flex h-5 w-5 shrink-0 items-center justify-center rounded-[4px] text-fg-subtle opacity-0 transition-opacity group-hover:opacity-100 hover:text-fg focus-visible:opacity-100">
              <Copy size={12} />
            </button>
          </li>
        ))}
      </ul>
      {companions.length > 0 && (
        <details className="mt-2 text-[12px]">
          <summary className="cursor-pointer text-fg-muted select-none hover:text-fg">
            Companion files ({companions.reduce((n, [, c]) => n + c.length, 0)})
          </summary>
          <ul className="mt-1.5 space-y-1">
            {companions.map(([fmt, list]) =>
              list.map((c) => (
                <li key={fmt + c.path} className="flex items-center gap-2 text-fg-subtle">
                  <span className="w-[38px] shrink-0 text-[10.5px] uppercase">{fmt}</span>
                  <span className="min-w-0 flex-1 truncate font-mono text-[11.5px]" title={clipTitle(c.path)}>
                    {clipText(c.path)}
                  </span>
                  <span className="shrink-0 text-[11px]">via {c.via}</span>
                </li>
              )),
            )}
          </ul>
        </details>
      )}
    </Block>
  );
}

function Analysis({ view }: { view: AssetView }) {
  const a = view.analysis;
  if (!a || a.reps.length === 0) return null;
  return (
    <Block title="Analysis" aside={a.truncated ? <span className="text-[11px] text-warning">truncated</span> : undefined}>
      <div className="space-y-2">
        {a.reps.map((r) => (
          <div key={r.format} className="rounded-[8px] border border-line">
            <div className="flex items-center gap-2 px-2.5 py-1.5 text-[11.5px]">
              <span className="font-semibold text-fg-muted uppercase">{r.format}</span>
              <span className="text-fg-subtle">{r.analyzer}</span>
              <span className={`ml-auto flex items-center gap-1 ${r.status === "ok" ? "text-success" : "text-warning"}`}>
                {r.status === "ok" && <Check size={11} />}
                {r.status}
              </span>
            </div>
            {r.reason && <div className="px-2.5 pb-1.5 text-[11.5px] text-warning">{r.reason}</div>}
            <Facts facts={r.facts} />
          </div>
        ))}
      </div>
    </Block>
  );
}

const isRecord = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

/** The analyzer's facts: the cache row is an envelope `{facts, index}` (real backend); the mock
 *  gives the facts directly. Empty lists are left out. */
export function factEntries(raw: unknown): [string, unknown][] {
  const f = isRecord(raw) && isRecord(raw.facts) ? raw.facts : raw;
  if (!isRecord(f)) return [];
  return Object.entries(f).filter(([, v]) => !(Array.isArray(v) && v.length === 0) && v !== null && v !== undefined);
}

/** One fact as text: numbers counted, bounds as a size, short lists joined, the rest as JSON. */
export function factText(k: string, v: unknown): string {
  if (typeof v === "number") return formatCount(v);
  if (typeof v === "boolean") return v ? "yes" : "no";
  if (k === "bounds" && Array.isArray(v) && v.length === 2 && v.every((p) => Array.isArray(p) && p.length === 3 && p.every((n) => typeof n === "number"))) {
    const [a, b] = v as number[][];
    return a.map((n, i) => +(b[i] - n).toFixed(2)).join(" × ");
  }
  if (Array.isArray(v) && v.every((x) => typeof x === "string" || typeof x === "number")) return `${v.length}: ${v.map((x) => clipText(String(x), 64)).join(", ")}`;
  if (typeof v === "string") return clipText(v);
  return clipText(JSON.stringify(v));
}

function Facts({ facts }: { facts: unknown }) {
  const entries = factEntries(facts).slice(0, 14);
  if (entries.length === 0) return null;
  return (
    <dl className="grid grid-cols-[96px_1fr] gap-x-3 gap-y-0.5 border-t border-line px-2.5 py-1.5 text-[12px]">
      {entries.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="truncate text-fg-subtle">{k.replace(/([A-Z])/g, " $1").toLowerCase()}</dt>
          <dd className="truncate text-fg tnum select-text" title={clipTitle(factText(k, v))}>
            {factText(k, v)}
          </dd>
        </div>
      ))}
    </dl>
  );
}

// ---- rig (WP-71U, contract v5 §19.24.2) ----------------------------------------------------------

/** Joint names are untrusted data: each is clipped, and the list is shown as text. */
const jointList = (names: string[], truncated?: boolean) => `${names.map((n) => clipText(n, 128)).join(", ")}${truncated ? ", …" : ""}`;

/** The asset's rig and the rigs whose clips play on it: exact, or compatible with the joints each
 *  side lacks. Computed by the backend from analysis facts; the panel only shows it. */
export function RigBlock({ rig }: { rig: RigSummary }) {
  return (
    <Block title="Rig" aside={<span className="text-[11.5px] text-fg-subtle tnum">{rig.joints} joints</span>}>
      <div data-testid="rig-block" data-rig={rig.signature} data-complete={rig.complete || undefined}>
        <div className="flex items-center gap-1.5 text-[12px]">
          <Bone size={12} className="shrink-0 text-fg-subtle" />
          <span className="truncate font-mono text-fg select-text" title={clipTitle(rig.signature)}>
            {clipText(rig.signature, 80)}
          </span>
        </div>
        {!rig.complete && <div className="mt-1 text-[11.5px] text-warning">The joint list is incomplete (too many names), so only the same rig is matched.</div>}
        {rig.matches.length === 0 ? (
          <div className="mt-1.5 text-[12px] text-fg-subtle">No other asset uses this rig or a compatible one.</div>
        ) : (
          <ul className="mt-1.5 divide-y divide-line overflow-hidden rounded-[8px] border border-line">
            {rig.matches.map((m) => (
              <RigMatchRow key={m.signature} m={m} />
            ))}
          </ul>
        )}
        {rig.matchesTruncated && <div className="mt-1 text-[11.5px] text-fg-subtle">Only the first {rig.matches.length} matches are shown.</div>}
      </div>
    </Block>
  );
}

function RigMatchRow({ m }: { m: RigMatch }) {
  const compatible = m.relation === "compatible";
  return (
    <li className="px-2.5 py-1.5 text-[12px]" data-relation={m.relation} data-signature={m.signature}>
      <div className="flex items-center gap-1.5">
        <span className={["shrink-0 rounded-[4px] px-1.5 py-px text-[10.5px] font-semibold tracking-wide uppercase", compatible ? "bg-[color-mix(in_srgb,var(--warning)_16%,transparent)] text-warning" : "bg-[color-mix(in_srgb,var(--success)_16%,transparent)] text-success"].join(" ")}>
          {compatible ? "compatible" : "exact"}
        </span>
        <span className="min-w-0 truncate font-mono text-[11.5px] text-fg" title={clipTitle(m.signature)}>
          {clipText(m.signature, 80)}
        </span>
        <span className="ml-auto shrink-0 text-[11px] text-fg-subtle tnum">{m.joints} joints</span>
      </div>
      <div className="mt-0.5 flex items-center gap-1.5 text-[11.5px] text-fg-muted tnum">
        <span>
          {formatCount(m.assets)} {m.assets === 1 ? "asset" : "assets"} · {formatCount(m.animations)} {m.animations === 1 ? "animation" : "animations"}
        </span>
        <button type="button" onClick={() => useDetail.getState().setRelatedMode("rig")} title="List them under Related" className="focus-ring ml-auto flex items-center gap-1 rounded-[4px] px-1 text-[11px] text-accent hover:underline">
          <ListTree size={11} /> List
        </button>
      </div>
      {compatible && (
        <dl className="mt-1 space-y-0.5 text-[11.5px]">
          <div data-testid="missing-here">
            <dt className="inline text-fg-subtle">Missing on this asset: </dt>
            <dd className="inline font-mono break-words text-fg select-text">{m.missingHere.length ? jointList(m.missingHere, m.missingTruncated) : "none"}</dd>
            {m.missingHere.length > 0 && <span className="text-fg-subtle"> (their tracks are dropped)</span>}
          </div>
          <div data-testid="missing-there">
            <dt className="inline text-fg-subtle">Missing on that rig: </dt>
            <dd className="inline font-mono break-words text-fg select-text">{m.missingThere.length ? jointList(m.missingThere, m.missingTruncated) : "none"}</dd>
            {m.missingThere.length > 0 && <span className="text-fg-subtle"> (they stay in bind pose)</span>}
          </div>
        </dl>
      )}
    </li>
  );
}
