import { Check, Copy, FolderOpen, FolderPlus, Layers, LoaderCircle, PackagePlus, SearchX, Terminal } from "lucide-react";
import { useState } from "react";
import { backend } from "../app/backendRef";
import { copyText } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { GRAMMAR } from "../lib/grammar";
import { hasFilters } from "../lib/filters";
import { useApp } from "../stores/appStore";
import { useSearch } from "../stores/searchStore";
import { Logo } from "./TopBar";

const DEFAULT_PATH_HINT = "C:\\Projects\\assetarium-catalog";

/** CLI lines that add packs to a catalog (contract §9). */
export function cliLines(catalog: string): { label: string; cmd: string }[] {
  const dir = catalog.trim() || DEFAULT_PATH_HINT;
  return [
    { label: "Check the catalog", cmd: `assetarium-cli --catalog "${dir}" doctor` },
    { label: "Add a pack", cmd: `assetarium-cli --catalog "${dir}" pack add <pack-name> --from "<folder of the pack>" --version 1.0.0` },
    { label: "Index what you added", cmd: `assetarium-cli --catalog "${dir}" scan` },
  ];
}

function Cmd({ label, cmd }: { label: string; cmd: string }) {
  const [done, setDone] = useState(false);
  return (
    <div>
      <div className="mb-1 text-[12px] text-fg-subtle">{label}</div>
      <div className="flex items-start gap-2 rounded-[8px] border border-line bg-surface-2 py-2 pr-1.5 pl-3">
        <code className="min-w-0 flex-1 font-mono text-[11.5px] leading-relaxed break-all text-fg-muted select-text">{cmd}</code>
        <button
          type="button"
          aria-label={`Copy command: ${label}`}
          onClick={() => {
            void copyText(cmd, "command");
            setDone(true);
            setTimeout(() => setDone(false), 1400);
          }}
          className="focus-ring flex h-6 w-6 shrink-0 items-center justify-center rounded-[5px] text-fg-subtle transition-colors hover:bg-tile-hover hover:text-fg"
        >
          {done ? <Check size={13} className="text-success" /> : <Copy size={13} />}
        </button>
      </div>
    </div>
  );
}

/** No catalog yet: pick or type the catalog folder; shows how to add packs. */
export function SetupScreen() {
  const opening = useApp((s) => s.opening);
  const error = useApp((s) => s.setupError);
  const problem = useApp((s) => s.state?.setupProblem);
  const [dir, setDir] = useState("");
  const desktop = backend().kind === "tauri";

  const open = () => void useApp.getState().setCatalog(dir);

  return (
    <div className="fade-in flex h-full w-full items-center justify-center overflow-y-auto p-8">
      <div className="w-full max-w-[560px]">
        <Logo size={44} />
        <h1 className="mt-5 font-[family-name:var(--font-display)] text-[24px] font-semibold tracking-[-0.015em] text-fg">Open your asset catalog</h1>
        <p className="mt-1.5 max-w-[470px] text-[13.5px] leading-relaxed text-fg-muted">
          The catalog is the folder that holds your pack manifests, tags and kits. It lives outside your asset folders, usually in its own git repository.
        </p>

        <div className="mt-6 flex gap-2">
          <input
            value={dir}
            onChange={(e) => setDir(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && dir.trim() && open()}
            placeholder={DEFAULT_PATH_HINT}
            aria-label="Catalog folder"
            aria-invalid={!!error}
            spellCheck={false}
            autoFocus
            className={["h-9 min-w-0 flex-1 rounded-[8px] border bg-surface-2 px-3 font-mono text-[12.5px] text-fg outline-none placeholder:text-fg-subtle focus:bg-surface", error ? "border-danger" : "border-transparent focus:border-accent"].join(" ")}
          />
          {desktop && (
            <button type="button" disabled={opening} onClick={() => void useApp.getState().pickCatalog()} className="focus-ring inline-flex h-9 shrink-0 items-center gap-2 rounded-[8px] border border-line px-3 text-[13px] font-medium text-fg transition-colors hover:bg-surface-2 disabled:opacity-60">
              <FolderOpen size={15} /> Browse…
            </button>
          )}
          <button type="button" disabled={opening || !dir.trim()} onClick={open} className="focus-ring inline-flex h-9 shrink-0 items-center gap-2 rounded-[8px] bg-accent px-4 text-[13px] font-semibold text-accent-fg transition-colors hover:bg-accent-hover disabled:opacity-50">
            {opening && <LoaderCircle size={15} className="spin" />}
            Open
          </button>
        </div>
        {(error || problem) && (
          <p role="alert" className={`mt-2 text-[12.5px] ${error ? "text-danger" : "text-fg-subtle"}`}>
            {error ?? problem}
          </p>
        )}

        <div className="mt-6 flex items-center gap-3 rounded-[10px] border border-line bg-surface px-4 py-3">
          <FolderPlus size={18} className="shrink-0 text-fg-muted" />
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-semibold text-fg">No catalog yet?</div>
            <div className="text-[12.5px] text-fg-muted">Create one in an empty folder, then add packs from the app.</div>
          </div>
          <button type="button" onClick={() => useDialogs.getState().openNewCatalog()} className="focus-ring inline-flex h-8 shrink-0 items-center gap-1.5 rounded-[8px] border border-line px-3 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2">
            <FolderPlus size={14} /> New catalog…
          </button>
        </div>

        <details className="mt-7 group">
          <summary className="flex cursor-pointer list-none items-center gap-2 text-[13px] font-semibold text-fg">
            <Terminal size={14} className="text-fg-muted" /> From a terminal instead
          </summary>
          <p className="mt-1 text-[12.5px] text-fg-muted">Assetarium never copies or changes your asset files.</p>
          <div className="mt-3 space-y-3">
            {cliLines(dir).map((c) => (
              <Cmd key={c.label} {...c} />
            ))}
          </div>
          <div className="mt-4 flex items-center gap-1.5 text-[12px] text-fg-subtle">
            <Terminal size={12} /> Run these where <code className="font-mono">assetarium-cli</code> is on your PATH.
          </div>
        </details>
      </div>
    </div>
  );
}

/** Catalog open but it holds no assets: add the first pack (WP-68), or see how from a terminal. */
export function EmptyCatalog({ path }: { path: string }) {
  const adding = useApp((s) => s.jobs.find((j) => j.job === "pack" && j.state === "running"));
  return (
    <div className="fade-in flex h-full items-center justify-center p-8" data-testid="empty-catalog">
      <div className="w-full max-w-[520px]">
        <PackagePlus size={28} strokeWidth={1.6} className="text-fg-subtle" />
        <h2 className="mt-3 text-[16px] font-semibold text-fg">{adding ? `Adding ${adding.pack ?? "a pack"}…` : "This catalog has no packs yet"}</h2>
        <p className="mt-1 truncate text-[12.5px] text-fg-muted">{path}</p>
        <p className="mt-3 text-[13px] text-fg-muted">
          {adding ? "The first assets appear here as soon as the pack is recorded. Progress is in the status bar." : "Add a pack folder: Assetarium reads it, records its files and gives every asset a permanent ID. Nothing is written into the folder."}
        </p>
        <div className="mt-4 flex gap-2">
          <button type="button" disabled={!!adding} onClick={() => useDialogs.getState().openAddPack()} className="focus-ring inline-flex h-9 items-center gap-2 rounded-[8px] bg-accent px-4 text-[13px] font-semibold text-accent-fg transition-colors hover:bg-accent-hover disabled:opacity-50">
            {adding ? <LoaderCircle size={15} className="spin" /> : <PackagePlus size={15} />} Add pack…
          </button>
          <button type="button" onClick={() => useDialogs.getState().openPacks()} className="focus-ring inline-flex h-9 items-center gap-2 rounded-[8px] border border-line px-3 text-[13px] font-medium text-fg transition-colors hover:bg-surface-2">
            <Layers size={15} /> Packs
          </button>
        </div>
        <details className="mt-7">
          <summary className="flex cursor-pointer list-none items-center gap-2 text-[12.5px] font-medium text-fg-muted">
            <Terminal size={13} /> From a terminal instead
          </summary>
          <div className="mt-3 space-y-3">
            {cliLines(path).map((c) => (
              <Cmd key={c.label} {...c} />
            ))}
          </div>
        </details>
      </div>
    </div>
  );
}

export function NoResults() {
  const q = useSearch((s) => s.resultsQuery);
  const filters = useSearch((s) => s.filters);
  const filtered = hasFilters(filters);
  return (
    <div className="fade-in flex h-full items-center justify-center p-8">
      <div className="w-full max-w-[440px]">
        <SearchX size={28} strokeWidth={1.6} className="text-fg-subtle" />
        <h2 className="mt-3 text-[16px] font-semibold text-fg">{q.trim() ? `No assets match “${q.trim()}”` : "No assets match these filters"}</h2>
        <p className="mt-1 text-[13px] text-fg-muted">Search covers names, paths, pack titles, tags and descriptions.</p>
        <div className="mt-3 flex gap-2">
          {q.trim() && (
            <button type="button" onClick={() => { const s = useSearch.getState(); s.setQuery(""); void s.runNow(); }} className="focus-ring h-8 rounded-[8px] border border-line px-3 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2">
              Clear search
            </button>
          )}
          {filtered && (
            <button type="button" onClick={() => useSearch.getState().setFilters({})} className="focus-ring h-8 rounded-[8px] border border-line px-3 text-[12.5px] font-medium text-fg transition-colors hover:bg-surface-2">
              Clear filters
            </button>
          )}
        </div>
        <dl className="mt-5 grid grid-cols-[auto_1fr] gap-x-5 gap-y-1.5 text-[12.5px]">
          {GRAMMAR.map((g) => (
            <div key={g.example} className="contents">
              <dt>
                <button type="button" onClick={() => { const s = useSearch.getState(); s.setQuery(g.example); void s.runNow(); }} className="focus-ring rounded-[5px] bg-surface-2 px-1.5 py-0.5 font-mono text-[12px] text-fg transition-colors hover:bg-tile-hover">
                  {g.example}
                </button>
              </dt>
              <dd className="self-center text-fg-muted">{g.meaning}</dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}

export function Searching() {
  return (
    <div className="fade-in flex h-full items-center justify-center p-8">
      <LoaderCircle size={22} className="spin text-accent" />
    </div>
  );
}
