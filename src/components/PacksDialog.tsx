// Packs (WP-68): every pack with release, asset count and its folder on this machine; a missing
// folder can be located again (`pack locate`: a sample of files is checked by size and hash first).
// WP-71U: each pack's license with Edit… (PackLicenseDialog, shown in place of this list).
// WP-78 (§19.27): own packs, detected licences, Check licences, the pack menu on every row
// (right-click or ⋯), a filter, and Removed packs with Restore (nothing is ever deleted).
import { ArchiveRestore, CircleCheck, ClipboardList, Ellipsis, FolderOpen, FolderSearch, Layers, LoaderCircle, PackagePlus, RefreshCcwDot, ScanSearch, Search } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { DetectOutcome, PackInfo, RemovedPack } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText, formatCount } from "../lib/format";
import { releaseLabel } from "../lib/packForm";
import { isMenuKey, openMenuAt, openMenuAtElement } from "./ContextMenuHost";
import { packMenuItems } from "./packMenus";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { Alert } from "./AddPackDialog";
import { btnGhost, btnOutline, btnPrimary, inputCls, Modal } from "./Modal";
import { PackLicenseDialog } from "./PackLicenseDialog";

export function PacksDialog() {
  const open = useDialogs((s) => s.packsOpen);
  if (!open) return null;
  return <Dialog />;
}

const STATUS: Record<PackInfo["rootStatus"], { label: string; cls: string }> = {
  available: { label: "available", cls: "text-success" },
  missing: { label: "missing", cls: "text-danger" },
  unset: { label: "not on this machine", cls: "text-warning" },
};

function Dialog() {
  const close = useDialogs((s) => s.closePacks);
  const generation = useApp((s) => s.state?.catalog?.generation ?? 0);
  const [packs, setPacks] = useState<PackInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [locating, setLocating] = useState<string | null>(null);
  const [removed, setRemoved] = useState<RemovedPack[]>([]);
  const [filter, setFilter] = useState("");
  const [checking, setChecking] = useState(false);
  const [checked, setChecked] = useState<DetectOutcome[] | null>(null);
  // Packs → Edit…: the license dialog replaces this one while open (one modal at a time), and
  // closing it comes back here.
  const [editing, setEditing] = useState<PackInfo | null>(null);

  useEffect(() => {
    let live = true;
    backend()
      .listPacks()
      .then((p) => live && (setPacks(p), setError(null)))
      .catch((e) => live && setError(errorMessage(e)));
    backend()
      .listRemovedPacks()
      .then((r) => live && setRemoved(r))
      .catch(() => live && setRemoved([]));
    return () => {
      live = false;
    };
  }, [generation]);

  // Check licences (§19.27.3): detect every pack's licence and record the clear ones.
  const checkLicenses = useCallback(async () => {
    setChecking(true);
    try {
      const out = await backend().detectLicenses(true, false);
      setChecked(out);
      const n = out.filter((o) => o.status === "recorded").length;
      if (n > 0) {
        toast.success(`${n} licence${n === 1 ? "" : "s"} recorded`, "Found in the packs' licence files; marked as detected.");
        void useApp.getState().refresh();
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setChecking(false);
    }
  }, []);

  const missing = packs?.filter((p) => p.rootStatus !== "available").length ?? 0;
  const q = filter.trim().toLowerCase();
  const shown = packs?.filter((p) => !q || p.pack.includes(q) || p.title.toLowerCase().includes(q)) ?? null;
  if (editing) return <PackLicenseDialog pack={editing.pack} title={editing.title} onClose={() => setEditing(null)} />;
  return (
    <Modal
      label="Packs"
      testId="packs-dialog"
      icon={<Layers size={15} className="shrink-0 text-fg-muted" />}
      title={packs ? `Packs (${packs.length})` : "Packs"}
      onClose={close}
      width={760}
      footer={
        <>
          <span className="mr-auto text-[12px] text-fg-subtle">{missing > 0 ? `${missing} ${missing === 1 ? "pack folder is" : "pack folders are"} not available on this machine` : packs ? "All pack folders are available" : ""}</span>
          <button type="button" onClick={() => void checkLicenses()} disabled={checking || !packs?.length} className={btnOutline} title="Find licences in the packs' licence files and record the clear ones" data-testid="check-licenses">
            {checking ? <LoaderCircle size={13} className="spin" /> : <ScanSearch size={13} />} Check licences
          </button>
          <button type="button" onClick={() => useDialogs.getState().openAddPack()} className={btnOutline}>
            <PackagePlus size={13} /> Add pack…
          </button>
          <button type="button" onClick={close} className={btnGhost}>
            Close
          </button>
        </>
      }
    >
      {error && <Alert tone="danger">{error}</Alert>}
      {!packs && !error && <div className="skeleton h-24 rounded-[8px] bg-tile" />}
      {packs && packs.length === 0 && (
        <div className="rounded-[8px] border border-dashed border-line px-3 py-6 text-center text-[12.5px] text-fg-muted">
          No packs yet.{" "}
          <button type="button" onClick={() => useDialogs.getState().openAddPack()} className="text-accent hover:underline">
            Add the first pack
          </button>
        </div>
      )}
      {checked && <CheckSummary out={checked} onClose={() => setChecked(null)} />}
      {packs && packs.length > 6 && (
        <div className="relative mb-2">
          <Search size={12} className="absolute top-1/2 left-2 -translate-y-1/2 text-fg-subtle" />
          <input aria-label="Filter packs" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter packs" className={`${inputCls} pl-7`} />
        </div>
      )}
      {shown && shown.length > 0 && (
        <table className="w-full table-fixed border-collapse text-[12.5px]">
          <thead>
            <tr className="text-left text-[11px] font-semibold tracking-wide text-fg-subtle uppercase">
              <th className="w-[34%] pb-1.5 font-semibold">Pack</th>
              <th className="w-[11%] pb-1.5 font-semibold">Release</th>
              <th className="w-[10%] pb-1.5 text-right font-semibold">Assets</th>
              <th className="pb-1.5 pl-4 font-semibold">Folder on this machine</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((p) => (
              <Row key={p.pack} p={p} open={locating === p.pack} onLocate={() => setLocating(locating === p.pack ? null : p.pack)} onDone={() => setLocating(null)} onEdit={() => setEditing(p)} />
            ))}
          </tbody>
        </table>
      )}
      {removed.length > 0 && <RemovedSection removed={removed} />}
    </Modal>
  );
}

function Row({ p, open, onLocate, onDone, onEdit }: { p: PackInfo; open: boolean; onLocate: () => void; onDone: () => void; onEdit: () => void }) {
  const st = STATUS[p.rootStatus];
  const ref = { pack: p.pack, title: p.title, available: p.rootStatus === "available", staged: p.staged };
  return (
    <>
      <tr
        className="border-t border-line align-top"
        data-pack={p.pack}
        data-root={p.rootStatus}
        onContextMenu={(e) => openMenuAt(e, `Pack ${p.title}`, packMenuItems(ref))}
        onKeyDown={(e) => {
          if (isMenuKey(e)) {
            e.preventDefault();
            openMenuAtElement(e.currentTarget, `Pack ${p.title}`, packMenuItems(ref));
          }
        }}
      >
        <td className="py-2 pr-2">
          <div className="truncate font-medium text-fg" title={p.title}>
            {clipText(p.title, 120)}
          </div>
          <div className="flex min-w-0 items-center gap-1 font-mono text-[11px] text-fg-subtle">
            <span className="truncate">{p.pack}</span>
            <span className="shrink-0">·</span>
            {p.license ? (
              <span className="truncate" data-testid={`license-of-${p.pack}`} title={p.licenseDetected ? `Found in the pack's licence file on ${p.licenseDetected}` : undefined}>
                {clipText(p.license, 64)}
                {p.licenseDetected && <span className="ml-1 font-sans text-fg-subtle">(detected)</span>}
              </span>
            ) : p.own ? (
              <span className="shrink-0 font-sans text-fg-muted" data-testid={`license-of-${p.pack}`} title="Your own pack: no licence needed">
                own pack
              </span>
            ) : (
              <span className="shrink-0 font-sans text-warning" data-testid={`license-of-${p.pack}`}>
                no license
              </span>
            )}
            <button type="button" onClick={onEdit} aria-label={`Edit the license of ${p.pack}`} title="Show the license files and set or change the license" className="focus-ring shrink-0 rounded-[4px] px-1 font-sans text-accent hover:underline" data-testid={`edit-${p.pack}`}>
              Edit…
            </button>
          </div>
        </td>
        <td className="py-2 font-mono text-[12px] text-fg-muted" title={releaseLabel(p.release)}>
          {releaseLabel(p.release) === p.release ? clipText(p.release, 32) : <span className="font-sans">no version</span>}
          {p.staged && (
            <div className="mt-0.5 font-sans text-[11px] text-accent" title={`A staged update to ${p.staged} is waiting for review`}>
              → {clipText(p.staged, 32)} staged
            </div>
          )}
        </td>
        <td className="py-2 text-right text-fg tnum">{formatCount(p.assets)}</td>
        <td className="py-2 pl-4">
          <div className="flex items-start gap-2">
            <div className="min-w-0 flex-1">
              <div className={`text-[11.5px] font-medium ${st.cls}`}>{st.label}</div>
              {p.root && (
                <div className="truncate font-mono text-[11px] text-fg-subtle" title={p.root}>
                  {p.root}
                </div>
              )}
            </div>
            {p.rootStatus !== "available" && (
              <button type="button" onClick={onLocate} aria-expanded={open} className={btnOutline}>
                <FolderSearch size={13} /> Locate…
              </button>
            )}
            {p.staged ? (
              <button type="button" onClick={() => useDialogs.getState().openUpdate(p.pack)} className={btnPrimary} data-testid={`review-${p.pack}`}>
                <ClipboardList size={13} /> Review
              </button>
            ) : (
              <button type="button" onClick={() => useDialogs.getState().openUpdate(p.pack)} className={btnOutline} title={`Stage a new release of ${p.pack}`} data-testid={`update-${p.pack}`}>
                <RefreshCcwDot size={13} /> Update…
              </button>
            )}
            <button type="button" aria-label={`More actions for ${p.pack}`} title="More actions" onClick={(e) => openMenuAtElement(e.currentTarget, `Pack ${p.title}`, packMenuItems(ref))} className="focus-ring flex h-8 w-8 shrink-0 items-center justify-center rounded-[7px] text-fg-muted hover:bg-surface-2 hover:text-fg" data-testid={`more-${p.pack}`}>
              <Ellipsis size={15} />
            </button>
          </div>
        </td>
      </tr>
      {open && (
        <tr>
          <td colSpan={4} className="pb-3">
            <Locate p={p} onDone={onDone} />
          </td>
        </tr>
      )}
    </>
  );
}

function Locate({ p, onDone }: { p: PackInfo; onDone: () => void }) {
  const [dir, setDir] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const desktop = backend().kind === "tauri";
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await backend().locatePack(p.pack, dir.trim());
      toast.success(`${p.pack} located`, `${r.verified} sampled files matched; folder set to ${r.root}`);
      void useApp.getState().refresh();
      onDone();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="rounded-[8px] border border-line bg-surface-2 p-3" data-testid="locate">
      <div className="text-[12px] text-fg-muted">
        Where is <span className="font-medium text-fg">{p.title}</span> {p.release} now? A sample of its files is checked by size and hash before the folder is used.
      </div>
      <div className="mt-2 flex gap-2">
        <input aria-label="New folder" value={dir} onChange={(e) => setDir(e.target.value)} onKeyDown={(e) => e.key === "Enter" && dir.trim() && void run()} placeholder="D:\game-assets\<pack folder>" spellCheck={false} className={`${inputCls} bg-surface font-mono`} />
        {desktop && (
          <button
            type="button"
            className={btnOutline}
            onClick={() =>
              void backend()
                .pickFolder(`Locate the folder of ${p.pack}`)
                .then((d) => d && setDir(d))
                .catch((e) => setError(errorMessage(e)))
            }
          >
            <FolderOpen size={13} /> Browse…
          </button>
        )}
        <button type="button" disabled={!dir.trim() || busy} onClick={() => void run()} className={btnPrimary}>
          {busy ? <LoaderCircle size={13} className="spin" /> : <CircleCheck size={13} />} Verify and use
        </button>
      </div>
      {error && <Alert tone="danger">{error}</Alert>}
    </div>
  );
}

const OUTCOME: Record<DetectOutcome["status"], string> = {
  recorded: "recorded",
  "would-record": "would record",
  kept: "kept",
  own: "own pack",
  ambiguous: "files disagree",
  unidentified: "file not identified",
  none: "no licence file",
  "no-folder": "folder not here",
  error: "failed",
};

function CheckSummary({ out, onClose }: { out: DetectOutcome[]; onClose: () => void }) {
  return (
    <div className="mb-3 rounded-[8px] border border-line bg-surface-2 p-3 text-[12px]" data-testid="license-check">
      <div className="mb-1.5 flex items-center justify-between">
        <span className="font-medium text-fg">Licence check</span>
        <button type="button" onClick={onClose} className="focus-ring rounded-[5px] px-1.5 text-fg-subtle hover:text-fg">
          Close
        </button>
      </div>
      <ul className="space-y-0.5">
        {out.map((o) => (
          <li key={o.pack} className="flex gap-2" data-status={o.status}>
            <span className="w-40 shrink-0 truncate font-mono text-fg-muted">{o.pack}</span>
            <span className={o.status === "recorded" ? "text-success" : o.status === "ambiguous" || o.status === "unidentified" ? "text-warning" : "text-fg-muted"}>
              {OUTCOME[o.status]}
              {o.license ? ` · ${o.license}` : ""}
              {o.file ? ` · ${clipText(o.file, 60)}` : ""}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function RemovedSection({ removed }: { removed: RemovedPack[] }) {
  return (
    <div className="mt-4" data-testid="removed-packs">
      <div className="mb-1 text-[11px] font-semibold tracking-wide text-fg-subtle uppercase">Removed packs</div>
      <div className="mb-2 text-[12px] text-fg-subtle">Hidden from search and the app. Their files and catalog entries were kept; restoring brings them back with the same asset IDs.</div>
      {removed.map((r) => (
        <RemovedRow key={r.pack} r={r} />
      ))}
    </div>
  );
}

function RemovedRow({ r }: { r: RemovedPack }) {
  const [dir, setDir] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const desktop = backend().kind === "tauri";
  const restore = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await backend().restorePack({ pack: r.pack, ...(dir.trim() ? { root: dir.trim() } : {}) });
      const warn = res.warnings.find((w) => w.startsWith("the pack is restored without a folder"));
      if (warn) toast.info(`${r.title} restored without a folder`, warn);
      else toast.success(`${r.title} restored`, res.root ? `Folder: ${res.root}` : "Point it at its folder with Locate… to browse its files.");
      void useApp.getState().refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="border-t border-line py-2" data-removed-pack={r.pack}>
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          <div className="truncate font-medium text-fg">{clipText(r.title, 120)}</div>
          <div className="font-mono text-[11px] text-fg-subtle">
            {r.pack} · {releaseLabel(r.release)} · {formatCount(r.assets)} assets · removed {r.removed}
          </div>
        </div>
        <input aria-label={`Folder of ${r.pack}`} value={dir} onChange={(e) => setDir(e.target.value)} placeholder="Folder (optional)" spellCheck={false} className={`${inputCls} w-56 font-mono`} />
        {desktop && (
          <button
            type="button"
            className={btnOutline}
            onClick={() =>
              void backend()
                .pickFolder(`The folder of ${r.pack}`)
                .then((d) => d && setDir(d))
                .catch((e) => setError(errorMessage(e)))
            }
          >
            <FolderOpen size={13} />
          </button>
        )}
        <button type="button" disabled={busy} onClick={() => void restore()} className={btnOutline} data-testid={`restore-${r.pack}`}>
          {busy ? <LoaderCircle size={13} className="spin" /> : <ArchiveRestore size={13} />} Restore
        </button>
      </div>
      {error && <Alert tone="danger">{error}</Alert>}
    </div>
  );
}
