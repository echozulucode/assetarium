import { Bone, Check, ChevronRight, Copy, Download, FolderSearch, Hand, Layers, Link2, Package, Play, X } from "lucide-react";
import { useEffect, useState } from "react";
import type { AssetView, RelatedResponse, TagDto } from "../api/types";
import { backend } from "../app/backendRef";
import { copyPaths, copyText, importAssets, revealAsset } from "../app/commands";
import { formatBytes, formatCount, modKey } from "../lib/format";
import { useDetail } from "../stores/detailStore";
import { cardCache } from "../stores/cardCache";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { toast, useUi } from "../stores/uiStore";
import { errorMessage } from "../api/errors";
import { KindIcon } from "./KindIcon";
import { Menu, type MenuEntry } from "./Menu";
import { ViewerSlot } from "./ViewerSlot";

export function DetailPanel() {
  const open = useUi((s) => s.detailOpen);
  const primary = useSelection((s) => s.primary);
  const count = useSelection((s) => s.selected.size);
  const id = count > 0 ? primary : null;
  useEffect(() => {
    useDetail.getState().show(count === 1 ? id : null);
  }, [id, count]);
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
            <span className="min-w-0 flex-1 truncate text-fg">{c?.name ?? "…"}</span>
            <span className="shrink-0 text-[11px] text-fg-subtle">{c?.pack}</span>
          </li>
        ))}
      </ul>
      {count > first.length && <div className="mt-1.5 text-[12px] text-fg-subtle">and {formatCount(count - first.length)} more</div>}
      <Actions ids={ids} />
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
    <div className={`p-3 transition-opacity duration-150 ${loading || view.detail.id !== wanted ? "opacity-60" : ""}`} data-detail-id={view.detail.id}>
      <ViewerSlot view={view} />
      <Header view={view} />
      <Actions ids={[view.detail.id]} view={view} />
      <Properties view={view} />
      <Files view={view} />
      <Tags tags={view.detail.tags} />
      {view.detail.kits.length > 0 && (
        <Block title="Kits">
          <div className="flex flex-wrap gap-1.5">
            {view.detail.kits.map((k) => (
              <span key={k.kit} className="flex items-center gap-1.5 rounded-[6px] bg-surface-2 px-2 py-1 text-[12px] text-fg-muted">
                <Layers size={12} /> {k.kit} <span className="text-fg-subtle">· {k.role}</span>
              </span>
            ))}
          </div>
        </Block>
      )}
      <Analysis view={view} />
      <Related />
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
    <div className="mt-3">
      <h2 className="font-[family-name:var(--font-display)] text-[16px] leading-tight font-semibold break-words text-fg select-text">{d.name}</h2>
      <button type="button" onClick={() => void copyText(d.handle, "handle")} title="Copy handle" className="focus-ring group mt-1 flex max-w-full items-center gap-1.5 rounded-[5px] text-left text-[11.5px] text-fg-subtle transition-colors hover:text-fg">
        <span className="truncate font-mono">{d.handle}</span>
        <Copy size={11} className="shrink-0 opacity-0 transition-opacity group-hover:opacity-100" />
      </button>
      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        <Pill>
          <KindIcon kind={d.kind} media={d.media} size={12} /> {d.kind}
        </Pill>
        {d.category && <Pill>{d.category}</Pill>}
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

function Pill({ children, tone }: { children: React.ReactNode; tone?: "warning" }) {
  return <span className={`flex h-[22px] items-center gap-1 rounded-full px-2 text-[11.5px] ${tone === "warning" ? "bg-[color-mix(in_srgb,var(--warning)_16%,transparent)] text-warning" : "bg-surface-2 text-fg-muted"}`}>{children}</span>;
}

function Actions({ ids, view }: { ids: string[]; view?: AssetView }) {
  const desktop = backend().kind === "tauri";
  const [anchor, setAnchor] = useState<{ rect: DOMRect; items: MenuEntry[] } | null>(null);
  const importMenu = async (rect: DOMRect) => {
    try {
      const projects = await backend().listProjects();
      const items: MenuEntry[] = projects.length
        ? [{ type: "heading", id: "h", label: ids.length > 1 ? `Import ${ids.length} assets into…` : "Import into project…" }, ...projects.map<MenuEntry>((p) => ({ id: p.path, label: p.path.split(/[\\/]/).pop() ?? p.path, secondary: p.engine ? `${p.path}  ·  ${p.engine}` : p.path, disabled: !p.exists, onSelect: () => void importAssets(p.path, ids) }))]
        : [{ id: "none", label: "No projects registered", secondary: "assetarium-cli projects add <DIR>", disabled: true, onSelect: () => {} }];
      setAnchor({ rect, items });
    } catch (e) {
      toast.error("Couldn't list projects", errorMessage(e));
    }
  };
  const primary = ids[0];
  return (
    <div className="mt-3">
      <div className="flex flex-wrap gap-1.5">
        <ActionButton icon={<Link2 size={13} />} label="Copy path" onClick={() => void copyPaths(ids)} />
        <ActionButton icon={<FolderSearch size={13} />} label="Reveal" disabled={!desktop || ids.length !== 1} title={desktop ? "Show in Explorer" : "Available in the desktop app"} onClick={() => void revealAsset(primary)} />
        <ActionButton icon={<Download size={13} />} label="Import…" onClick={(e) => void importMenu(e.currentTarget.getBoundingClientRect())} />
      </div>
      {desktop && (
        <div className="mt-2 flex items-center gap-1.5 text-[11.5px] text-fg-subtle">
          <Hand size={12} /> Drag {view ? "the card" : "the selection"} into a folder or the engine's file dock
        </div>
      )}
      {anchor && <Menu at={anchor.rect} items={anchor.items} onClose={() => setAnchor(null)} minWidth={300} label="Import" />}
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
    <span className="flex min-w-0 flex-1 font-mono text-[11.5px] select-text" title={path}>
      {i > 0 && <span className="min-w-0 truncate text-fg-subtle">{path.slice(0, i + 1)}</span>}
      <span className="shrink-0 text-fg-muted">{path.slice(i + 1)}</span>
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
    ["License", d.license],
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
              <dd className="truncate text-fg select-text" title={v}>
                {v}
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
  return (
    <Block title="Files" aside={<span className="text-[11.5px] text-fg-subtle">{d.reps.length} format{d.reps.length === 1 ? "" : "s"}</span>}>
      <ul className="divide-y divide-line overflow-hidden rounded-[8px] border border-line">
        {d.reps.map((r) => (
          <li key={r.format} className="group flex items-center gap-2 px-2.5 py-1.5">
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
                  <span className="min-w-0 flex-1 truncate font-mono text-[11.5px]" title={c.path}>
                    {c.path}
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

const SOURCE_TITLE: Record<TagDto["source"], string> = {
  fact: "Read from the file",
  publisher: "From the publisher's data",
  rules: "Rule pack",
  llm: "Suggested by the classifier",
  override: "Set by you",
  folder: "From the folder name",
};

function Tags({ tags }: { tags: TagDto[] }) {
  if (tags.length === 0) return null;
  return (
    <Block title="Tags">
      <div className="flex flex-wrap gap-1.5">
        {tags.map((t) => (
          <button
            key={t.tag + t.source}
            type="button"
            title={`${SOURCE_TITLE[t.source]}${t.confidence !== undefined ? ` · ${Math.round(t.confidence * 100)}%` : ""}${t.provisional ? " · provisional" : ""}`}
            onClick={() => {
              const s = useSearch.getState();
              s.setFilters({ ...s.filters, tags: [...new Set([...(s.filters.tags ?? []), t.tag])] });
            }}
            className={["focus-ring flex h-[22px] items-center gap-1 rounded-full px-2 text-[11.5px] transition-colors hover:bg-tile-hover", t.provisional ? "border border-dashed border-line-strong text-fg-muted" : "bg-surface-2 text-fg"].join(" ")}
          >
            {t.tag}
            <span className="text-[9.5px] text-fg-subtle uppercase">{t.provisional ? "?" : t.source === "override" ? "you" : ""}</span>
          </button>
        ))}
      </div>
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

function Facts({ facts }: { facts: unknown }) {
  if (!facts || typeof facts !== "object") return null;
  const entries = Object.entries(facts as Record<string, unknown>).slice(0, 14);
  if (entries.length === 0) return null;
  return (
    <dl className="grid grid-cols-[96px_1fr] gap-x-3 gap-y-0.5 border-t border-line px-2.5 py-1.5 text-[12px]">
      {entries.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="truncate text-fg-subtle">{k.replace(/([A-Z])/g, " $1").toLowerCase()}</dt>
          <dd className="truncate text-fg tnum select-text">{typeof v === "number" ? formatCount(v) : typeof v === "object" ? JSON.stringify(v) : String(v)}</dd>
        </div>
      ))}
    </dl>
  );
}

const MODES: { id: RelatedResponse["mode"]; label: string }[] = [
  { id: "family", label: "Family" },
  { id: "kit", label: "Kit" },
  { id: "rig", label: "Rig" },
];

function Related() {
  const related = useDetail((s) => s.related);
  const mode = useDetail((s) => s.relatedMode);
  const loading = useDetail((s) => s.relatedLoading);
  return (
    <Block
      title="Related"
      aside={
        <div role="radiogroup" aria-label="Related by" className="flex rounded-[6px] bg-surface-2 p-0.5">
          {MODES.map((m) => (
            <button key={m.id} type="button" role="radio" aria-checked={mode === m.id} onClick={() => useDetail.getState().setRelatedMode(m.id)} className={["focus-ring h-5 rounded-[5px] px-2 text-[11px] font-medium transition-colors", mode === m.id ? "bg-surface text-fg" : "text-fg-subtle hover:text-fg"].join(" ")}>
              {m.label}
            </button>
          ))}
        </div>
      }
    >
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
                title={`Search for ${r.name}`}
                className="focus-ring flex w-full items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-surface-2"
              >
                <KindIcon kind={r.kind} size={12} className="shrink-0 text-fg-subtle" />
                <span className="min-w-0 flex-1 truncate text-[12.5px] text-fg">{r.name}</span>
                <ChevronRight size={12} className="shrink-0 text-fg-subtle" />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <div className="text-[12px] text-fg-subtle">{mode === "rig" ? "No assets share this rig." : "Nothing related found."}</div>
      )}
    </Block>
  );
}
