// Import dialog (WP-64, contract §19.5.6/§19.5.7): registered projects (`list_projects`), format and
// destination folder, then `import_into_project` and its result (written, skipped, kept).
import { CircleAlert, CircleCheck, Download, FolderGit2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import type { ProjectDto, SyncResult } from "../api/types";
import { errorMessage } from "../api/errors";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { importItems, projectName } from "../app/importPlan";
import { clipText, formatCount } from "../lib/format";
import { useApp } from "../stores/appStore";
import { cardCache } from "../stores/cardCache";
import { useUi } from "../stores/uiStore";
import { KindIcon } from "./KindIcon";

export function ImportDialog() {
  const ids = useDialogs((s) => s.importIds);
  if (!ids) return null;
  return createPortal(<Dialog ids={ids} />, document.body);
}

function Dialog({ ids }: { ids: string[] }) {
  const close = useDialogs((s) => s.closeImport);
  const preferred = useApp((s) => s.settings?.preferredFormat);
  const [projects, setProjects] = useState<ProjectDto[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [project, setProject] = useState<string>("");
  const [format, setFormat] = useState<string>("");
  const [dest, setDest] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<SyncResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const cards = useMemo(() => ids.map((id) => cardCache.byId(id)), [ids]);
  const formats = useMemo(() => [...new Set(cards.flatMap((c) => c?.formats ?? []))].sort(), [cards]);

  useEffect(() => {
    useUi.getState().popoverOpened();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      useUi.getState().popoverClosed();
    };
  }, [close]);

  useEffect(() => {
    backend()
      .listProjects()
      .then((p) => {
        setProjects(p);
        const first = p.find((x) => x.exists);
        if (first) setProject(first.path);
      })
      .catch((e) => setLoadError(errorMessage(e)));
  }, []);

  const run = async () => {
    if (!project) return;
    setBusy(true);
    setError(null);
    try {
      setResult(await backend().importIntoProject(project, importItems(ids, format || null, dest)));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center bg-[var(--scrim)]" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div role="dialog" aria-modal="true" aria-label="Import into project" data-import-dialog={result ? "done" : "open"} className="toast-in flex max-h-[80vh] w-[520px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-[12px] border border-line bg-elevated shadow-[var(--shadow-float)]">
        <header className="flex h-11 shrink-0 items-center justify-between border-b border-line px-4">
          <span className="flex min-w-0 items-center gap-2 truncate text-[13.5px] font-semibold text-fg">
            <Download size={15} className="shrink-0 text-fg-muted" /> Import {ids.length === 1 ? clipText(cards[0]?.name ?? "asset", 80) : `${formatCount(ids.length)} assets`}
          </span>
          <button type="button" aria-label="Close" onClick={close} className="focus-ring flex h-6 w-6 items-center justify-center rounded-[5px] text-fg-subtle hover:bg-surface-2 hover:text-fg">
            <X size={14} />
          </button>
        </header>

        <div className="scroll-quiet min-h-0 flex-1 overflow-y-auto p-4">
          {ids.length > 1 && (
            <ul className="mb-3 max-h-[96px] overflow-y-auto rounded-[8px] border border-line text-[12px]">
              {cards.map((c, i) => (
                <li key={ids[i]} className="flex items-center gap-2 border-b border-line px-2.5 py-1 last:border-b-0">
                  {c && <KindIcon kind={c.kind} media={c.media} size={12} className="shrink-0 text-fg-subtle" />}
                  <span className="min-w-0 flex-1 truncate text-fg">{clipText(c?.name ?? ids[i])}</span>
                  <span className="max-w-[40%] truncate text-[11px] text-fg-subtle">{clipText(c?.pack, 64)}</span>
                </li>
              ))}
            </ul>
          )}

          <div className="mb-1.5 text-[11.5px] font-semibold tracking-wide text-fg-subtle uppercase">Project</div>
          {loadError ? (
            <div className="text-[12.5px] text-danger">{loadError}</div>
          ) : !projects ? (
            <div className="skeleton h-14 rounded-[8px] bg-tile" />
          ) : projects.length === 0 ? (
            <div className="rounded-[8px] border border-dashed border-line px-3 py-3 text-[12.5px] text-fg-muted">
              No projects registered. Register one with <code className="font-mono text-fg">assetarium-cli projects add &lt;DIR&gt;</code>.
            </div>
          ) : (
            <div role="radiogroup" aria-label="Project" className="overflow-hidden rounded-[8px] border border-line">
              {projects.map((p) => (
                <label key={p.path} className={["flex cursor-pointer items-center gap-2.5 border-b border-line px-3 py-2 last:border-b-0", p.exists ? "hover:bg-surface-2" : "cursor-not-allowed opacity-50", project === p.path ? "bg-accent-soft" : ""].join(" ")}>
                  <input type="radio" name="project" value={p.path} disabled={!p.exists} checked={project === p.path} onChange={() => setProject(p.path)} className="accent-[var(--accent)]" />
                  <FolderGit2 size={14} className="shrink-0 text-fg-muted" />
                  <span className="min-w-0 flex-1">
                    <span className="block text-[12.5px] font-medium text-fg">{projectName(p.path)}</span>
                    <span className="block truncate font-mono text-[11px] text-fg-subtle" title={p.path}>
                      {p.path}
                    </span>
                  </span>
                  <span className="shrink-0 text-[11px] text-fg-subtle">{p.exists ? (p.engine ?? "") : "missing"}</span>
                </label>
              ))}
            </div>
          )}

          <div className="mt-4 grid grid-cols-[1fr_1.4fr] gap-3">
            <label className="text-[12px] text-fg-muted">
              Format
              <select aria-label="Format" value={format} onChange={(e) => setFormat(e.target.value)} className="focus-ring mt-1 block h-8 w-full rounded-[6px] border border-line bg-surface-2 px-1.5 text-[12.5px] text-fg">
                <option value="">Default{preferred ? ` (prefers ${preferred})` : ""}</option>
                {formats.map((f) => (
                  <option key={f} value={f}>
                    {f.toUpperCase()}
                  </option>
                ))}
              </select>
            </label>
            <label className="text-[12px] text-fg-muted">
              Destination folder
              <input aria-label="Destination folder" value={dest} onChange={(e) => setDest(e.target.value)} placeholder="assets/vendor/<pack>/ (default)" className="focus-ring mt-1 block h-8 w-full rounded-[6px] border border-line bg-surface-2 px-2 font-mono text-[12px] text-fg placeholder:font-sans placeholder:text-fg-subtle" />
            </label>
          </div>

          {error && (
            <div role="alert" className="mt-3 flex items-start gap-2 rounded-[8px] bg-danger-soft px-3 py-2 text-[12.5px] text-danger">
              <CircleAlert size={14} className="mt-px shrink-0" /> {error}
            </div>
          )}
          {result && <ResultList r={result} />}
        </div>

        <footer className="flex h-12 shrink-0 items-center justify-end gap-2 border-t border-line px-4">
          <button type="button" onClick={close} className="focus-ring h-8 rounded-[7px] px-3 text-[12.5px] text-fg-muted hover:bg-surface-2 hover:text-fg">
            {result ? "Close" : "Cancel"}
          </button>
          {!result && (
            <button type="button" disabled={!project || busy} onClick={() => void run()} className="focus-ring flex h-8 items-center gap-1.5 rounded-[7px] bg-accent px-3 text-[12.5px] font-medium text-accent-fg hover:bg-accent-hover disabled:opacity-45">
              <Download size={13} /> {busy ? "Importing" : "Import"}
            </button>
          )}
        </footer>
      </div>
    </div>
  );
}

function ResultList({ r }: { r: SyncResult }) {
  const rows: { tone: "ok" | "warn"; label: string; detail: string }[] = [
    ...r.written.map((w) => ({ tone: "ok" as const, label: "written", detail: w.dest })),
    ...r.kept.map((k) => ({ tone: "warn" as const, label: "kept", detail: `${k.dest} (${k.reason})` })),
    ...r.skipped.map((s) => ({ tone: "warn" as const, label: "skipped", detail: `${clipText(cardCache.byId(s.id)?.name ?? s.id)}: ${clipText(s.reason)}` })),
  ];
  return (
    <div className="mt-4" data-testid="import-result">
      <div className="mb-1.5 flex items-center gap-2 text-[12.5px] text-fg">
        <CircleCheck size={14} className="text-success" />
        {r.written.length} written{r.kept.length ? `, ${r.kept.length} kept` : ""}
        {r.skipped.length ? `, ${r.skipped.length} skipped` : ""}
        {r.lockUpdated && <span className="text-fg-subtle">· assets.lock updated</span>}
      </div>
      <ul className="max-h-[160px] overflow-y-auto rounded-[8px] border border-line">
        {rows.map((x, i) => (
          <li key={i} className="flex items-center gap-2 border-b border-line px-2.5 py-1 text-[12px] last:border-b-0">
            <span className={`w-[52px] shrink-0 text-[10.5px] font-semibold uppercase ${x.tone === "ok" ? "text-success" : "text-warning"}`}>{x.label}</span>
            <TailPath text={x.detail} />
          </li>
        ))}
      </ul>
    </div>
  );
}

/** A path whose folder part shrinks first; the file name stays visible. */
function TailPath({ text }: { text: string }) {
  const i = text.lastIndexOf("/");
  return (
    <span className="flex min-w-0 flex-1 font-mono text-[11.5px]" title={text}>
      {i > 0 && <span className="min-w-0 truncate text-fg-subtle">{text.slice(0, i + 1)}</span>}
      <span className="shrink-0 text-fg-muted">{text.slice(i + 1)}</span>
    </span>
  );
}
