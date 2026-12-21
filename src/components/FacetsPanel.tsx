import { Check, ChevronDown, ChevronRight, EyeOff, Folder, FolderOpen, Search } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { FacetGroup, FilterSpec, PackDto } from "../api/types";
import { errorMessage } from "../api/errors";
import { backend } from "../app/backendRef";
import { canonGroup, GROUP_ORDER, groupLabel, hasFilters, isActive, toggleFilter } from "../lib/filters";
import { clipText, formatCount } from "../lib/format";
import { useApp } from "../stores/appStore";
import { sortFormats, useHiddenFormats } from "../stores/hiddenFormats";
import { useSearch } from "../stores/searchStore";
import { isMenuKey, openMenuAt, openMenuAtElement } from "./ContextMenuHost";
import { folderMenuItems, packMenuItems } from "./packMenus";

const OPEN_BY_DEFAULT = new Set(["folders", "pack", "kind", "category", "tag", "format", "props"]);
const COLLAPSED_COUNT = 8;
const NO_PACKS: PackDto[] = [];
const NO_FORMATS: string[] = [];

export function FacetsPanel() {
  const facets = useSearch((s) => s.facets);
  const filters = useSearch((s) => s.filters);
  const packs = useApp((s) => s.state?.catalog?.packs ?? NO_PACKS);
  const titles = useMemo(() => new Map(packs.map((p) => [p.pack, p.title] as const)), [packs]);

  const groups = useMemo(() => {
    const byName = new Map<string, FacetGroup>();
    for (const g of facets?.groups ?? []) byName.set(canonGroup(g.name), { ...g, name: canonGroup(g.name) });
    const fixed = GROUP_ORDER.filter((n) => byName.has(n));
    const extra = [...byName.keys()].filter((n) => !GROUP_ORDER.includes(n)).sort();
    return [...fixed, ...extra].map((n) => byName.get(n)!);
  }, [facets]);

  const set = (f: FilterSpec) => useSearch.getState().setFilters(f);
  const props = groups.filter((g) => g.name === "rigged" || g.name === "animated");

  return (
    <aside aria-label="Filters" className="flex h-full w-[264px] shrink-0 flex-col border-r border-line bg-surface">
      <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3">
        <span className="text-[12px] font-semibold tracking-wide text-fg-muted uppercase">Filters</span>
        {hasFilters(filters) && (
          <button type="button" onClick={() => set({})} className="focus-ring rounded-[5px] px-1.5 py-0.5 text-[12px] text-accent transition-colors hover:bg-accent-soft">
            Clear all
          </button>
        )}
      </div>
      <div className="scroll-quiet min-h-0 flex-1 overflow-y-auto pb-4">
        <Section id="folders" title="Folders">
          <FolderTree />
        </Section>
        {groups
          .filter((g) => g.name !== "rigged" && g.name !== "animated")
          .map((g) => (
            <Section key={g.name} id={g.name} title={groupLabel(g.name)} count={g.values.length + g.other}>
              <FacetValues group={g} filters={filters} titles={titles} onToggle={(v) => set(toggleFilter(filters, g.name, v))} />
            </Section>
          ))}
        {props.length > 0 && (
          <Section id="props" title="Properties">
            {props.map((g) => {
              const yes = g.values.find((v) => v.value === "true");
              return (
                <ValueRow
                  key={g.name}
                  label={groupLabel(g.name)}
                  count={yes?.count ?? 0}
                  active={isActive(filters, g.name, "true")}
                  onClick={() => set(toggleFilter(filters, g.name, "true"))}
                />
              );
            })}
          </Section>
        )}
      </div>
    </aside>
  );
}

function Section({ id, title, count, children }: { id: string; title: string; count?: number; children: React.ReactNode }) {
  const [open, setOpen] = useState(OPEN_BY_DEFAULT.has(id));
  return (
    <section className="border-b border-line px-1.5 py-1">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
        className="focus-ring flex h-7 w-full items-center gap-1 rounded-[6px] px-1.5 text-left transition-colors hover:bg-surface-2"
      >
        {open ? <ChevronDown size={13} className="text-fg-subtle" /> : <ChevronRight size={13} className="text-fg-subtle" />}
        <span className="flex-1 text-[12.5px] font-semibold text-fg">{title}</span>
        {count !== undefined && <span className="text-[11px] text-fg-subtle tnum">{formatCount(count)}</span>}
      </button>
      {open && <div className="pb-1.5">{children}</div>}
    </section>
  );
}

function valueLabel(group: string, value: string, titles: Map<string, string>): string {
  if (group === "pack") return titles.get(value) ?? value;
  if (group === "tileSize") return `${value} px`;
  if (group === "status") return value.charAt(0).toUpperCase() + value.slice(1);
  return value;
}

function FacetValues({ group, filters, titles, onToggle }: { group: FacetGroup; filters: FilterSpec; titles: Map<string, string>; onToggle: (v: string) => void }) {
  const [text, setText] = useState("");
  const [all, setAll] = useState(false);
  const isTags = group.name === "tag";
  const isFormat = group.name === "format";
  const hiddenList = useApp((s) => s.state?.hiddenFormats ?? NO_FORMATS);
  const hidden = useMemo(() => new Set(hiddenList.map((f) => f.toLowerCase())), [hiddenList]);
  // Selected values stay visible even when the current result set has no assets with them.
  const values = useMemo(() => {
    const present = new Set(group.values.map((v) => v.value));
    const missing = selectedOf(filters, group.name).filter((v) => !present.has(v)).map((value) => ({ value, count: 0 }));
    // §19.25.6: formats are alphabetical (case-insensitive), never re-sorted by count.
    return isFormat ? sortFormats([...missing, ...group.values], (v) => v.value) : [...missing, ...group.values];
  }, [group, filters, isFormat]);
  const q = text.trim().toLowerCase();
  const shown = q ? values.filter((v) => v.value.toLowerCase().includes(q)) : values;
  const limited = isTags || all ? shown : shown.slice(0, COLLAPSED_COUNT);
  return (
    <div>
      {isTags && (
        <div className="relative mx-1.5 mb-1.5">
          <Search size={12} className="absolute top-1/2 left-2 -translate-y-1/2 text-fg-subtle" />
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Filter tags"
            aria-label="Filter tags"
            className="h-7 w-full rounded-[6px] border border-transparent bg-surface-2 pr-2 pl-7 text-[12px] text-fg outline-none placeholder:text-fg-subtle focus:border-accent"
          />
        </div>
      )}
      <div className={isTags ? "scroll-quiet max-h-[236px] overflow-y-auto" : ""}>
        {limited.map((v) => (
          <ValueRow
            key={v.value}
            label={valueLabel(group.name, v.value, titles)}
            count={v.count}
            active={isActive(filters, group.name, v.value)}
            onClick={() => onToggle(v.value)}
            hidden={isFormat && hidden.has(v.value.toLowerCase())}
            onMenu={group.name === "pack" ? (e) => packMenu(e, v.value, titles.get(v.value) ?? v.value) : undefined}
          />
        ))}
        {limited.length === 0 && <div className="px-2 py-1 text-[12px] text-fg-subtle">No matches</div>}
      </div>
      {!isTags && shown.length > COLLAPSED_COUNT && (
        <button type="button" onClick={() => setAll((a) => !a)} className="focus-ring mx-1.5 mt-0.5 rounded-[5px] px-1.5 py-0.5 text-[12px] text-fg-muted transition-colors hover:bg-surface-2 hover:text-fg">
          {all ? "Show fewer" : `Show ${shown.length - COLLAPSED_COUNT} more`}
        </button>
      )}
      {group.other > 0 && <div className="px-2 pt-0.5 text-[11px] text-fg-subtle">+ {formatCount(group.other)} more not listed</div>}
      {isFormat && (
        <button type="button" onClick={() => useHiddenFormats.getState().openDialog()} className="focus-ring mx-1.5 mt-0.5 flex items-center gap-1 rounded-[5px] px-1.5 py-0.5 text-[12px] text-fg-muted transition-colors hover:bg-surface-2 hover:text-fg">
          <EyeOff size={12} /> Hidden formats…
        </button>
      )}
    </div>
  );
}

function selectedOf(f: FilterSpec, group: string): string[] {
  const map: Record<string, string[] | undefined> = { pack: f.packs, kind: f.kinds, category: f.categories, tag: f.tags, format: f.formats, license: f.licenses };
  if (map[group]) return map[group]!;
  if (group === "tileSize") return f.tileSize != null ? [String(f.tileSize)] : [];
  if (group === "status") return f.status ? [f.status] : [];
  return (f.facets ?? []).filter(([n]) => n === group).map(([, v]) => v);
}

function ValueRow({ label, count, active, onClick, hidden, onMenu }: { label: string; count: number; active: boolean; onClick: () => void; hidden?: boolean; onMenu?: (e: React.MouseEvent | React.KeyboardEvent) => void }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={active}
      onClick={onClick}
      onContextMenu={onMenu}
      onKeyDown={onMenu ? (e) => isMenuKey(e) && (e.preventDefault(), onMenu(e)) : undefined}
      data-hidden-format={hidden ? "1" : undefined}
      title={hidden ? (active ? "Hidden on this machine; shown because it is selected" : "Hidden on this machine: select it to show its assets") : undefined}
      className={["focus-ring flex h-[26px] w-full items-center gap-2 rounded-[6px] px-2 text-left transition-colors duration-100", active ? "bg-accent-soft" : "hover:bg-surface-2", count === 0 && !active ? "opacity-50" : ""].join(" ")}
    >
      <span className={["flex h-[14px] w-[14px] shrink-0 items-center justify-center rounded-[4px] border transition-colors", active ? "border-accent bg-accent text-accent-fg" : "border-line-strong"].join(" ")}>{active && <Check size={10} strokeWidth={3} />}</span>
      <span className={`min-w-0 flex-1 truncate text-[12.5px] ${active ? "font-medium text-fg" : "text-fg-muted"}`}>{clipText(label)}</span>
      {hidden && (
        <span className="flex shrink-0 items-center gap-0.5 text-[10.5px] text-fg-subtle" aria-label="hidden">
          <EyeOff size={11} /> hidden
        </span>
      )}
      <span className="shrink-0 text-[11.5px] text-fg-subtle tnum">{formatCount(count)}</span>
    </button>
  );
}

// ---- folder tree (list_folders, lazily per pack) -------------------------------------------------

interface Listing {
  subfolders: { name: string; path: string; assets: number }[];
}

function FolderTree() {
  const packs = useApp((s) => s.state?.catalog?.packs ?? NO_PACKS);
  const filters = useSearch((s) => s.filters);
  return (
    <div>
      {packs.map((p) => (
        <FolderNode key={p.pack} pack={p.pack} label={p.title} path="" depth={0} count={p.assets} filters={filters} />
      ))}
    </div>
  );
}

const listingCache = new Map<string, Promise<Listing>>();

function loadListing(pack: string, folder: string): Promise<Listing> {
  const key = `${pack}|${folder}`;
  let p = listingCache.get(key);
  if (!p) {
    p = backend()
      .listFolders(pack, folder || undefined)
      .then((l) => ({ subfolders: ((l.subfolders as Listing["subfolders"]) ?? []).slice() }));
    p.catch(() => listingCache.delete(key));
    listingCache.set(key, p);
  }
  return p;
}

export function clearFolderCache(): void {
  listingCache.clear();
}

function FolderNode({ pack, label, path, depth, count, filters }: { pack: string; label: string; path: string; depth: number; count: number; filters: FilterSpec }) {
  const [open, setOpen] = useState(false);
  const [kids, setKids] = useState<Listing["subfolders"] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const active = (filters.packs ?? []).length === 1 && filters.packs![0] === pack && (filters.folder ?? "") === path && (path !== "" || filters.folder == null);
  const generation = useSearch((s) => s.generation);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    // WP-66 D1: a failed listing shows an error row with a retry, never an unhandled rejection.
    loadListing(pack, path).then(
      (l) => {
        if (!alive) return;
        setFailed(null);
        setKids(l.subfolders);
      },
      (e: unknown) => {
        if (!alive) return;
        setKids(null);
        setFailed(errorMessage(e));
      },
    );
    return () => {
      alive = false;
    };
  }, [open, pack, path, generation, attempt]);

  const available = useApp((s) => s.state?.catalog?.packs.find((p) => p.pack === pack)?.available ?? false);
  const menu = (e: React.MouseEvent | React.KeyboardEvent) => {
    const items = path === "" ? packMenuItems({ pack, title: label, available }) : folderMenuItems(pack, path, available);
    const what = path === "" ? `Pack ${label}` : `Folder ${path}`;
    if ("clientX" in e) openMenuAt(e, what, items);
    else openMenuAtElement(e.currentTarget, what, items);
  };
  const select = () => {
    const s = useSearch.getState();
    if (active) s.setFilters({ ...filters, packs: undefined, folder: null });
    else s.setFilters({ ...filters, packs: [pack], folder: path || null });
  };

  return (
    <div>
      <div
        className={["flex h-[26px] items-center rounded-[6px] pr-2 transition-colors", active ? "bg-accent-soft" : "hover:bg-surface-2"].join(" ")}
        style={{ paddingLeft: 4 + depth * 12 }}
        data-tree-pack={pack}
        data-tree-folder={path}
        onContextMenu={menu}
        onKeyDown={(e) => {
          if (isMenuKey(e)) {
            e.preventDefault();
            menu(e);
          }
        }}
      >
        <button type="button" aria-label={open ? "Collapse" : "Expand"} aria-expanded={open} onClick={() => setOpen((o) => !o)} className="focus-ring flex h-5 w-5 shrink-0 items-center justify-center rounded-[4px] text-fg-subtle hover:text-fg">
          {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        </button>
        <button type="button" onClick={select} aria-pressed={active} className="focus-ring flex min-w-0 flex-1 items-center gap-1.5 rounded-[5px] text-left">
          {open ? <FolderOpen size={13} className="shrink-0 text-fg-subtle" /> : <Folder size={13} className="shrink-0 text-fg-subtle" />}
          <span className={`min-w-0 flex-1 truncate text-[12.5px] ${active ? "font-medium text-fg" : "text-fg-muted"}`}>{clipText(label)}</span>
          <span className="shrink-0 text-[11.5px] text-fg-subtle tnum">{formatCount(count)}</span>
        </button>
      </div>
      {open && failed !== null && (
        <div role="alert" className="flex min-h-[26px] items-center gap-1.5 pr-2 text-[12px] text-danger" style={{ paddingLeft: 28 + depth * 12 }}>
          <span className="min-w-0 flex-1 truncate" title={failed.slice(0, 1024)}>
            Could not list folders
          </span>
          <button type="button" onClick={() => setAttempt((a) => a + 1)} className="focus-ring shrink-0 rounded-[5px] px-1.5 py-0.5 text-[12px] text-accent hover:bg-accent-soft">
            Retry
          </button>
        </div>
      )}
      {open && kids && kids.map((k) => <FolderNode key={k.path} pack={pack} label={k.name} path={k.path} depth={depth + 1} count={k.assets} filters={filters} />)}
    </div>
  );
}

function packMenu(e: React.MouseEvent | React.KeyboardEvent, pack: string, title: string) {
  const available = useApp.getState().state?.catalog?.packs.find((p) => p.pack === pack)?.available ?? false;
  const items = packMenuItems({ pack, title, available });
  if ("clientX" in e) openMenuAt(e, `Pack ${title}`, items);
  else openMenuAtElement(e.currentTarget, `Pack ${title}`, items);
}
