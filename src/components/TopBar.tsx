import { Check, ChevronDown, Download, EyeOff, FolderOpen, FolderPlus, Layers, PackagePlus, PanelLeft, PanelRight, RefreshCcwDot, RefreshCw, RotateCw, Settings2, SquareTerminal } from "lucide-react";
import { useState } from "react";
import type { Settings } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clampCell, MAX_CELL, MIN_CELL } from "../lib/gridMath";
import { useApp } from "../stores/appStore";
import { formatListText, useHiddenFormats } from "../stores/hiddenFormats";
import { useUi } from "../stores/uiStore";
import { jobItems } from "./JobsMenu";
import { Menu, type MenuEntry } from "./Menu";
import { hasPendingUpdate, updateStore, useUpdateStore, type UpdateState } from "../stores/updateStore";
import { SearchBar } from "./SearchBar";

export function TopBar() {
  const facetsOpen = useUi((s) => s.facetsOpen);
  const detailOpen = useUi((s) => s.detailOpen);
  const hasCatalog = useApp((s) => !!s.state?.catalog);
  return (
    <header className="flex h-[52px] shrink-0 items-center gap-3 border-b border-line bg-surface px-3">
      <Brand />
      {hasCatalog && (
        <>
          <IconToggle label="Filters panel" shortcut="Ctrl+B" active={facetsOpen} onClick={() => useUi.getState().setFacetsOpen(!facetsOpen)}>
            <PanelLeft size={16} />
          </IconToggle>
          <div className="flex min-w-0 flex-1 justify-center">
            <div className="flex w-full max-w-[760px]">
              <SearchBar />
            </div>
          </div>
          <SizeSlider />
          <IconToggle label="Details panel" active={detailOpen} onClick={() => useUi.getState().setDetailOpen(!detailOpen)}>
            <PanelRight size={16} />
          </IconToggle>
          <SettingsMenu />
        </>
      )}
    </header>
  );
}

function Brand() {
  const path = useApp((s) => s.state?.catalog?.path);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const name = path ? path.split(/[\\/]/).filter(Boolean).pop() : null;
  const items: MenuEntry[] = [
    { type: "heading", id: "h", label: "Catalog" },
    { id: "path", label: name ?? "No catalog", secondary: path ?? "", icon: <Check size={14} className="text-accent" />, onSelect: () => {} },
    { type: "separator", id: "s" },
    { id: "add-pack", label: "Add pack…", icon: <PackagePlus size={14} />, onSelect: () => useDialogs.getState().openAddPack() },
    { id: "update-pack", label: "Update pack…", icon: <RefreshCcwDot size={14} />, secondary: "stage a new release, review, apply", onSelect: () => useDialogs.getState().openUpdate() },
    { id: "packs", label: "Packs…", icon: <Layers size={14} />, secondary: "releases, folders, locate", onSelect: () => useDialogs.getState().openPacks() },
    { type: "separator", id: "s2" },
    { id: "new", label: "New catalog…", icon: <FolderPlus size={14} />, onSelect: () => useDialogs.getState().openNewCatalog() },
    {
      id: "pick",
      label: "Open another catalog…",
      icon: <FolderOpen size={14} />,
      onSelect: () => {
        void (backend().kind === "tauri" ? useApp.getState().pickCatalog() : Promise.resolve());
      },
      disabled: backend().kind !== "tauri",
    },
  ];
  return (
    <>
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        onClick={(e) => setAnchor(anchor ? null : e.currentTarget.getBoundingClientRect())}
        className={["focus-ring flex h-[34px] min-w-0 max-w-[280px] shrink-0 items-center gap-2 rounded-[8px] px-2 text-left transition-colors duration-150", anchor ? "bg-surface-2" : "hover:bg-surface-2"].join(" ")}
        title={path}
      >
        <Logo />
        <span className="flex min-w-0 flex-col leading-tight">
          <span className="font-[family-name:var(--font-display)] text-[13.5px] font-semibold tracking-[-0.01em] text-fg">Assetarium</span>
          {name && <span className="truncate text-[11px] text-fg-subtle">{name}</span>}
        </span>
        {path && <ChevronDown size={13} className={`shrink-0 text-fg-subtle transition-transform duration-150 ${anchor ? "rotate-180" : ""}`} />}
      </button>
      {anchor && path && <Menu at={anchor} items={items} onClose={() => setAnchor(null)} minWidth={320} label="Catalog" />}
    </>
  );
}

/** A small isometric crate: the app's mark (a generic shape, not anyone's logo). */
export function Logo({ size = 26 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden className="shrink-0">
      <polygon points="16,4 27,10 16,16 5,10" fill="var(--accent)" />
      <polygon points="5,10 16,16 16,28 5,22" fill="var(--accent)" opacity=".55" />
      <polygon points="27,10 16,16 16,28 27,22" fill="var(--accent)" opacity=".3" />
    </svg>
  );
}

function IconToggle({ label, shortcut, active, onClick, children }: { label: string; shortcut?: string; active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={active}
      title={shortcut ? `${label} (${shortcut})` : label}
      onClick={onClick}
      className={["focus-ring flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-[7px] transition-colors duration-150", active ? "bg-surface-2 text-fg" : "text-fg-subtle hover:bg-surface-2 hover:text-fg"].join(" ")}
    >
      {children}
    </button>
  );
}

function SizeSlider() {
  const cell = useApp((s) => s.settings?.cellSize ?? 160);
  return (
    <label className="flex shrink-0 items-center gap-2 text-[11px] text-fg-subtle" title="Thumbnail size">
      <span className="hidden lg:inline">Size</span>
      <input
        type="range"
        min={MIN_CELL}
        max={MAX_CELL}
        step={8}
        value={cell}
        aria-label="Thumbnail size"
        onChange={(e) => void useApp.getState().updateSettings({ cellSize: clampCell(Number(e.target.value)) })}
        className="h-1 w-24 cursor-pointer accent-[var(--accent)]"
      />
    </label>
  );
}

const BACKGROUNDS: { id: Settings["background"]; label: string }[] = [
  { id: "checker", label: "Checkerboard" },
  { id: "dark", label: "Dark" },
  { id: "white", label: "White" },
];
const FORMATS: Settings["preferredFormat"][] = ["glb", "gltf", "fbx", "obj"];

const hiddenSummary = (h: string[]) => (h.length ? `hidden here: ${formatListText(h)}` : "nothing hidden");
const NO_HIDDEN: string[] = [];

/** The "Updates" section of the settings menu (Iconarium; contract v5 §19.27.7). Failed and
 *  offline checks look like idle. */
export function updateEntries(state: UpdateState, currentVersion: string | null): MenuEntry[] {
  const name = currentVersion ? `Assetarium ${currentVersion}` : "Assetarium";
  const head: MenuEntry = { type: "heading", id: "hu", label: "Updates" };
  switch (state.kind) {
    case "available":
      return [
        head,
        { id: "upd-get", label: `Update to ${state.version}`, secondary: "Download now, install on restart", icon: <Download size={14} className="text-accent" />, keepOpen: true, onSelect: () => void updateStore.getState().startDownload() },
      ];
    case "downloading":
      return [head, { id: "upd-dl", label: state.percent === null ? `Downloading ${state.version}…` : `Downloading ${state.version}… ${state.percent}%`, disabled: true, onSelect: () => {} }];
    case "ready-to-install":
      return [
        head,
        { id: "upd-restart", label: "Restart to update", secondary: `Installs ${state.version} and reopens Assetarium`, icon: <RotateCw size={14} className="text-accent" />, onSelect: () => void updateStore.getState().restart() },
      ];
    default:
      return [
        head,
        {
          id: "upd-check",
          label: state.kind === "checking" ? "Checking for updates…" : "Check for updates",
          secondary: state.kind === "up-to-date" ? `${name} is up to date` : name,
          icon: <RefreshCw size={14} className={state.kind === "checking" ? "spin" : undefined} />,
          disabled: state.kind === "checking",
          keepOpen: true,
          onSelect: () => void updateStore.getState().checkForUpdates(),
        },
      ];
  }
}

function SettingsMenu() {
  const settings = useApp((s) => s.settings);
  const updateState = useUpdateStore((s) => s.state);
  const currentVersion = useUpdateStore((s) => s.currentVersion);
  const pending = hasPendingUpdate(updateState);
  const updaterAvailable = updateState.kind !== "idle" || currentVersion !== null;
  const hidden = useApp((s) => s.state?.hiddenFormats ?? NO_HIDDEN);
  const jobs = useApp((s) => s.jobs);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const items: MenuEntry[] = settings
    ? [
        { type: "heading", id: "h1", label: "Preferred 3D format" },
        ...FORMATS.map<MenuEntry>((f) => ({ id: `f-${f}`, label: f.toUpperCase(), role: "menuitemradio", checked: settings.preferredFormat === f, onSelect: () => void useApp.getState().updateSettings({ preferredFormat: f }) })),
        { type: "separator", id: "s1" },
        { type: "heading", id: "h2", label: "Image background" },
        ...BACKGROUNDS.map<MenuEntry>((b) => ({ id: `b-${b.id}`, label: b.label, role: "menuitemradio", checked: settings.background === b.id, onSelect: () => void useApp.getState().updateSettings({ background: b.id }) })),
        { type: "separator", id: "s2" },
        { id: "auto", label: "Analyze new packs automatically", role: "menuitemcheckbox", checked: settings.autoAnalyze, keepOpen: true, onSelect: () => void useApp.getState().updateSettings({ autoAnalyze: !settings.autoAnalyze }) },
        { id: "grid", label: "Show grid in 3D viewer", role: "menuitemcheckbox", checked: settings.viewerGrid, keepOpen: true, onSelect: () => void useApp.getState().updateSettings({ viewerGrid: !settings.viewerGrid }) },
        // §19.25.6 (WP-72U): machine-local list; the dialog round-trips setHiddenFormats.
        { id: "hidden-formats", label: "Hidden formats…", icon: <EyeOff size={14} />, secondary: hiddenSummary(hidden), onSelect: () => useHiddenFormats.getState().openDialog() },
        { type: "separator", id: "s3" },
        { type: "heading", id: "h3", label: "Catalog" },
        { id: "add-pack", label: "Add pack…", icon: <PackagePlus size={14} />, onSelect: () => useDialogs.getState().openAddPack() },
        { id: "update-pack", label: "Update pack…", icon: <RefreshCcwDot size={14} />, onSelect: () => useDialogs.getState().openUpdate() },
        { id: "packs", label: "Packs…", icon: <Layers size={14} />, onSelect: () => useDialogs.getState().openPacks() },
        { type: "separator", id: "s4" },
        ...jobItems(jobs, undefined).filter((e) => e.type !== "heading" && e.id !== "add-pack" && e.id !== "update-pack"),
        { type: "separator", id: "s5" },
        { id: "cli", label: "Command line & MCP…", icon: <SquareTerminal size={14} />, secondary: "where assetarium-cli is; MCP registration", onSelect: () => useDialogs.getState().openCli() },
        ...(updaterAvailable ? [{ type: "separator", id: "s6" } as MenuEntry, ...updateEntries(updateState, currentVersion)] : []),
      ]
    : [];
  return (
    <>
      <button
        type="button"
        aria-label={pending ? "Settings — update available" : "Settings"}
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        title={pending ? "Settings — update available" : "Settings"}
        onClick={(e) => setAnchor(anchor ? null : e.currentTarget.getBoundingClientRect())}
        className={["focus-ring relative flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-[7px] transition-colors duration-150", anchor ? "bg-surface-2 text-fg" : "text-fg-subtle hover:bg-surface-2 hover:text-fg"].join(" ")}
      >
        <Settings2 size={16} />
        {/* The update feature's only claim on attention: one small dot. */}
        {pending && <span data-testid="update-dot" className="absolute top-[5px] right-[5px] h-[6px] w-[6px] rounded-full bg-accent" />}
      </button>
      {anchor && <Menu at={anchor} items={items} onClose={() => setAnchor(null)} align="end" minWidth={260} label="Settings" />}
    </>
  );
}
