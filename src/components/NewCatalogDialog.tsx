// New catalog (WP-68): pick or type an empty (or new) folder; it gets the layout the first
// `pack add` writes (`packs/`, `.gitignore`, `.gitattributes`), optionally `git init` (only when git
// is on PATH; no commit), and the app opens it.
import { FolderOpen, FolderPlus, LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { GitInfo } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { isAbsolutePath } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { Alert } from "./AddPackDialog";
import { btnGhost, btnOutline, btnPrimary, inputCls, labelCls, Modal } from "./Modal";

export function NewCatalogDialog() {
  const open = useDialogs((s) => s.newCatalogOpen);
  if (!open) return null;
  return <Dialog />;
}

function Dialog() {
  const close = useDialogs((s) => s.closeNewCatalog);
  const desktop = backend().kind === "tauri";
  const [dir, setDir] = useState("");
  const [git, setGit] = useState<GitInfo | null>(null);
  const [gitInit, setGitInit] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    backend()
      .detectGit()
      .then(setGit)
      .catch(() => setGit({ found: false, path: null }));
  }, []);

  const browse = async () => {
    try {
      const p = await backend().pickFolder("Choose or create an empty folder for the catalog");
      if (p) setDir(p);
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await backend().initCatalog(dir.trim(), !!git?.found && gitInit);
      useApp.getState().applyState(r.state);
      toast.success("Catalog created", `${r.created.join(", ")}${r.git ? " (git repository, nothing committed)" : ""}`);
      for (const w of r.warnings) toast.error("Catalog created with a warning", w);
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const typed = dir.trim();
  const pathProblem = typed && !isAbsolutePath(typed) ? "Enter the full path of the folder." : null;
  return (
    <Modal
      label="New catalog"
      testId="new-catalog-dialog"
      icon={<FolderPlus size={15} className="shrink-0 text-fg-muted" />}
      title="New catalog"
      onClose={close}
      width={540}
      footer={
        <>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={!typed || !!pathProblem || busy} onClick={() => void create()} className={btnPrimary}>
            {busy ? <LoaderCircle size={13} className="spin" /> : <FolderPlus size={13} />} Create and open
          </button>
        </>
      }
    >
      <p className="mb-3 text-[12.5px] text-fg-muted">The catalog holds pack manifests, IDs, tags and kits. Choose an empty folder, or type a new one inside an existing folder. It must not be inside an asset folder.</p>
      <label className={labelCls} htmlFor="new-catalog-dir">
        Catalog folder
      </label>
      <div className="mt-1 flex gap-2">
        <input id="new-catalog-dir" value={dir} onChange={(e) => setDir(e.target.value)} placeholder="C:\Projects\assetarium-catalog" spellCheck={false} autoFocus className={`${inputCls} font-mono`} />
        {desktop && (
          <button type="button" onClick={() => void browse()} className={btnOutline}>
            <FolderOpen size={13} /> Browse…
          </button>
        )}
      </div>
      {pathProblem && <div className="mt-1 text-[11.5px] text-danger">{pathProblem}</div>}
      <div className="mt-4 text-[12.5px]" data-testid="git-option">
        {git === null ? (
          <span className="text-fg-subtle">Looking for git…</span>
        ) : git.found ? (
          <label className="flex items-start gap-2 text-fg">
            <input type="checkbox" checked={gitInit} onChange={(e) => setGitInit(e.target.checked)} className="mt-0.5 accent-[var(--accent)]" />
            <span>
              Make it a git repository (<code className="font-mono">git init</code>; nothing is committed)
              <span className="block truncate font-mono text-[11px] text-fg-subtle" title={git.path ?? ""}>
                {git.path}
              </span>
            </span>
          </label>
        ) : (
          <span className="text-fg-subtle">git was not found on PATH. You can run git init in the folder later.</span>
        )}
      </div>
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}
