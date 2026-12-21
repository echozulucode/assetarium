// Add pack (WP-68): choose a folder, a bounded preflight (file count, nested repositories, the
// runbook's warnings and refusals), then the `pack add` form. The add runs as the `pack` job; its
// progress shows in the status bar and the jobs menu. WP-71U: the license and its file are
// pre-filled from the backend's detection with a "detected from <file> — check" note; pressing Add
// is the confirmation, and an ambiguous detection fills in nothing.
import { CircleAlert, FolderOpen, FolderSearch, LoaderCircle, PackagePlus, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorMessage } from "../api/errors";
import type { PackPreflight, PreflightNote } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { formatCount } from "../lib/format";
import { formatBytes, ignoreProblem, joinPath, licenseProblem, packIdProblem, splitIgnore, versionProblem, withIgnore } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { ListingDialog } from "./AddListingForm";
import { btnGhost, btnOutline, btnPrimary, inputCls, labelCls, Modal } from "./Modal";
import { DetectedNote, LicenseFiles, licenseFileProblem, licensePrefill } from "./PackLicenseDialog";

export const RULE_LABEL: Record<string, string> = { default: "Default", kaykit: "KayKit", kenney: "Kenney", limezu: "LimeZu" };

export function AddPackDialog() {
  const open = useDialogs((s) => s.addPack);
  const listing = useDialogs((s) => s.addPackListing);
  if (!open) return null;
  // WP-69: an older release from a hash listing (advanced) is its own form.
  if (listing) return <ListingDialog onFolder={() => useDialogs.setState({ addPackListing: false })} />;
  return <Dialog initialDir={open.dir} />;
}

interface Form {
  pack: string;
  version: string;
  title: string;
  license: string;
  /** Pack-relative license file, recorded with the license. */
  licenseFile: string;
  rules: string;
  sha256: boolean;
  ignore: string;
  chain: boolean;
  /** The developer made this pack: no licence needed (contract v5 §19.27.2). */
  own: boolean;
}

const EMPTY: Form = { pack: "", version: "", title: "", license: "", licenseFile: "", rules: "default", sha256: false, ignore: "", chain: true, own: false };

function Dialog({ initialDir }: { initialDir: string }) {
  const close = useDialogs((s) => s.closeAddPack);
  const packs = useApp((s) => s.state?.catalog?.packs);
  const taken = useMemo(() => packs?.map((p) => p.pack) ?? [], [packs]);
  const desktop = backend().kind === "tauri";
  const [dir, setDir] = useState(initialDir);
  const [pf, setPf] = useState<PackPreflight | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [form, setForm] = useState<Form>(EMPTY);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seq = useRef(0);

  const check = useCallback(async (path: string) => {
    const p = path.trim();
    if (!p) return;
    const mine = ++seq.current;
    setChecking(true);
    setCheckError(null);
    setPf(null);
    setError(null);
    try {
      const r = await backend().preflightPack(p);
      if (mine !== seq.current) return;
      setPf(r);
      const lic = licensePrefill(r.license);
      setForm((f) => ({ ...EMPTY, sha256: f.sha256, chain: f.chain, pack: r.suggestedPack, version: r.suggestedVersion ?? "", title: r.suggestedTitle, rules: r.suggestedRules, license: lic?.id ?? "", licenseFile: lic?.file ?? "" }));
    } catch (e) {
      if (mine === seq.current) setCheckError(errorMessage(e));
    } finally {
      if (mine === seq.current) setChecking(false);
    }
  }, []);

  useEffect(() => {
    if (initialDir.trim()) void check(initialDir);
  }, [initialDir, check]);

  const browse = async () => {
    try {
      const p = await backend().pickFolder("Choose the pack folder");
      if (p) {
        setDir(p);
        void check(p);
      }
    } catch (e) {
      setCheckError(errorMessage(e));
    }
  };

  const useFolder = (sub: string) => {
    if (!pf) return;
    const p = joinPath(pf.folder, sub);
    setDir(p);
    void check(p);
  };

  const problems = useMemo(
    () => ({
      pack: packIdProblem(form.pack, taken),
      // No version is valid (§19.27.4): free or self-made packs.
      version: versionProblem(form.version, { optional: true }),
      license: licenseProblem(form.license),
      licenseFile: licenseFileProblem(form.licenseFile) ?? (form.licenseFile.trim() && !form.license.trim() ? "Enter the license to record its file." : null),
      ignore: ignoreProblem(form.ignore),
    }),
    [form, taken],
  );
  const valid = !problems.pack && !problems.version && !problems.license && !problems.licenseFile && !problems.ignore;
  const prefill = useMemo(() => licensePrefill(pf?.license), [pf]);
  const canAdd = !!pf && !pf.blocked && valid && !busy && !checking;

  const submit = async () => {
    if (!pf || !canAdd) return;
    setBusy(true);
    setError(null);
    try {
      await backend().addPack({
        dir: pf.folder,
        pack: form.pack.trim(),
        version: form.version.trim(),
        title: form.title.trim() || null,
        license: form.license.trim() || null,
        licenseFile: (form.license.trim() && form.licenseFile.trim()) || null,
        rules: form.rules,
        sha256: form.sha256,
        ignore: splitIgnore(form.ignore),
        chain: form.chain,
        own: form.own,
      });
      toast.info(`Adding ${form.pack.trim()}`, "Progress shows in the status bar; you can keep browsing.");
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const set = <K extends keyof Form>(k: K, v: Form[K]) => setForm((f) => ({ ...f, [k]: v }));

  return (
    <Modal
      label="Add pack"
      testId="add-pack-dialog"
      icon={<PackagePlus size={15} className="shrink-0 text-fg-muted" />}
      title="Add pack"
      onClose={close}
      width={620}
      footer={
        <>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={!canAdd} onClick={() => void submit()} className={btnPrimary} data-testid="add-pack-submit">
            {busy ? <LoaderCircle size={13} className="spin" /> : <PackagePlus size={13} />} Add pack
          </button>
        </>
      }
    >
      <p className="mb-3 text-[12.5px] text-fg-muted">
        Assetarium reads the folder and records it in the catalog. Nothing is written into the folder.{" "}
        <button type="button" onClick={() => useDialogs.setState({ addPackListing: true })} className="text-accent hover:underline" data-testid="add-pack-listing-mode">
          Add an older release from a hash listing (advanced)
        </button>
      </p>
      <label className={labelCls} htmlFor="add-pack-dir">
        Pack folder
      </label>
      <div className="mt-1 flex gap-2">
        <input
          id="add-pack-dir"
          value={dir}
          onChange={(e) => {
            setDir(e.target.value);
            setPf(null);
          }}
          onKeyDown={(e) => e.key === "Enter" && void check(dir)}
          placeholder="C:\resources\game-assets\<pack folder>"
          spellCheck={false}
          className={`${inputCls} font-mono`}
        />
        {desktop && (
          <button type="button" onClick={() => void browse()} className={btnOutline}>
            <FolderOpen size={13} /> Browse…
          </button>
        )}
        <button type="button" disabled={!dir.trim() || checking} onClick={() => void check(dir)} className={btnOutline}>
          {checking ? <LoaderCircle size={13} className="spin" /> : <FolderSearch size={13} />} Check
        </button>
      </div>
      {checkError && <Alert tone="danger">{checkError}</Alert>}
      {checking && <div className="skeleton mt-3 h-16 rounded-[8px] bg-tile" />}

      {pf && (
        <div data-testid="preflight" data-blocked={pf.blocked || undefined}>
          <Summary pf={pf} />
          {pf.notes.length > 0 && (
            <ul className="mt-2 space-y-1.5">
              {pf.notes.map((n, i) => (
                <NoteRow key={i} n={n} ignored={!!n.ignore && splitIgnore(form.ignore).includes(n.ignore)} onIgnore={(g) => set("ignore", withIgnore(form.ignore, g))} onUseFolder={useFolder} />
              ))}
            </ul>
          )}
          {!pf.blocked && (
            <div className="mt-4 grid grid-cols-2 gap-x-3 gap-y-3">
              <Field label="Pack ID" problem={form.pack ? problems.pack : null} hint="Permanent: handles start with it and it cannot be changed later.">
                <input aria-label="Pack ID" value={form.pack} onChange={(e) => set("pack", e.target.value.toLowerCase())} spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <Field label="Version (optional)" problem={problems.version} hint="Release label, e.g. 1.0.0. Leave empty if the pack has no version (free or not purchased).">
                <input aria-label="Version" value={form.version} onChange={(e) => set("version", e.target.value)} placeholder="no version" spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <Field label="Title">
                <input aria-label="Title" value={form.title} onChange={(e) => set("title", e.target.value)} className={inputCls} />
              </Field>
              <Field label="Rule pack" hint={form.rules === pf.suggestedRules && pf.suggestedRules !== "default" ? "Suggested from the folder name." : undefined}>
                <select aria-label="Rule pack" value={form.rules} onChange={(e) => set("rules", e.target.value)} className={inputCls}>
                  {pf.rulePacks.map((r) => (
                    <option key={r} value={r}>
                      {RULE_LABEL[r] ?? r}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="License (SPDX, optional)" problem={problems.license}>
                <input aria-label="License" value={form.license} onChange={(e) => set("license", e.target.value)} placeholder="CC0-1.0" spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <Field label="License file (in the pack, optional)" problem={problems.licenseFile}>
                <input aria-label="License file" value={form.licenseFile} onChange={(e) => set("licenseFile", e.target.value)} placeholder="License.txt" spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <label className="col-span-2 -mt-1 flex items-start gap-2 text-[12.5px] text-fg">
                <input type="checkbox" aria-label="I made this pack" checked={form.own} onChange={(e) => set("own", e.target.checked)} className="mt-0.5 accent-[var(--accent)]" />
                <span>
                  I made this pack
                  <span className="block text-[11.5px] text-fg-subtle">Your own packs need no licence. Otherwise a licence found in the pack&rsquo;s licence file is recorded when it is clear.</span>
                </span>
              </label>
              {(prefill || (pf.license && pf.license.candidates.length > 0)) && (
                <div className="col-span-2 -mt-1 space-y-1.5" data-testid="add-pack-license">
                  <DetectedNote prefill={prefill} id={form.license} file={form.licenseFile} />
                  <LicenseFiles det={pf.license} onUseFile={(path) => set("licenseFile", path)} />
                </div>
              )}
              <div className="col-span-2">
                <Field label="Ignore (one pattern per line)" problem={problems.ignore}>
                  <textarea aria-label="Ignore patterns" value={form.ignore} onChange={(e) => set("ignore", e.target.value)} rows={2} placeholder="*.url" spellCheck={false} className={`${inputCls} h-auto resize-y py-1.5 font-mono`} />
                </Field>
              </div>
              <label className="col-span-2 flex items-center gap-2 text-[12.5px] text-fg">
                <input type="checkbox" checked={form.sha256} onChange={(e) => set("sha256", e.target.checked)} className="accent-[var(--accent)]" />
                Also record SHA-256 for every file
              </label>
              <label className="col-span-2 -mt-1.5 flex items-center gap-2 text-[12.5px] text-fg">
                <input type="checkbox" aria-label="Then analyze, render thumbnails and classify" checked={form.chain} onChange={(e) => set("chain", e.target.checked)} className="accent-[var(--accent)]" />
                Then analyze, render thumbnails and classify the new pack
              </label>
            </div>
          )}
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}

function Summary({ pf }: { pf: PackPreflight }) {
  return (
    <div className="mt-3 rounded-[8px] border border-line bg-surface-2 px-3 py-2">
      <div className="truncate font-mono text-[11.5px] text-fg-subtle" title={pf.folder}>
        {pf.folder}
      </div>
      <div className="mt-0.5 text-[12.5px] text-fg tnum">
        {pf.complete ? `${formatCount(pf.files)} files · ${formatBytes(pf.bytes)}` : `at least ${formatCount(pf.files)} files · ${formatBytes(pf.bytes)} so far`}
        <span className="text-fg-subtle"> · checked in {pf.elapsedMs < 1000 ? `${pf.elapsedMs} ms` : `${(pf.elapsedMs / 1000).toFixed(1)} s`}</span>
      </div>
      {pf.topFolders.length > 0 && (
        <div className="mt-1 flex flex-wrap gap-1">
          {pf.topFolders.slice(0, 10).map((t) => (
            <span key={t} className="rounded-[4px] bg-tile px-1.5 py-px text-[11px] text-fg-muted">
              {t}/
            </span>
          ))}
          {pf.topFolders.length > 10 && <span className="text-[11px] text-fg-subtle">+{pf.topFolders.length - 10} more</span>}
        </div>
      )}
    </div>
  );
}

function NoteRow({ n, ignored, onIgnore, onUseFolder }: { n: PreflightNote; ignored: boolean; onIgnore: (g: string) => void; onUseFolder: (f: string) => void }) {
  const danger = n.blocking;
  return (
    <li data-note={n.code} className={["flex items-start gap-2 rounded-[8px] px-3 py-2 text-[12.5px]", danger ? "bg-danger-soft text-danger" : "bg-[color-mix(in_srgb,var(--warning)_12%,transparent)] text-fg"].join(" ")}>
      {danger ? <CircleAlert size={14} className="mt-px shrink-0" /> : <TriangleAlert size={14} className="mt-px shrink-0 text-warning" />}
      <div className="min-w-0 flex-1">
        <div>{n.message}</div>
        {n.code === "kenney_bundle_root" && n.folders.length > 0 && (
          <div className="mt-1.5 flex flex-wrap gap-1.5">
            {n.folders.map((f) => (
              <button key={f} type="button" onClick={() => onUseFolder(f)} className="focus-ring rounded-[6px] border border-line bg-surface px-2 py-0.5 text-[11.5px] text-fg hover:bg-surface-2">
                Use “{f}”
              </button>
            ))}
          </div>
        )}
      </div>
      {n.ignore && (
        <button type="button" disabled={ignored} onClick={() => onIgnore(n.ignore!)} className="focus-ring shrink-0 rounded-[6px] border border-line bg-surface px-2 py-0.5 text-[11.5px] text-fg hover:bg-surface-2 disabled:opacity-60">
          {ignored ? "Ignored" : "Ignore it"}
        </button>
      )}
    </li>
  );
}

export function Field({ label, hint, problem, children }: { label: string; hint?: string; problem?: string | null; children: React.ReactNode }) {
  return (
    <div>
      <div className={labelCls}>{label}</div>
      <div className="mt-1">{children}</div>
      {problem ? <div className="mt-1 text-[11.5px] text-danger">{problem}</div> : hint ? <div className="mt-1 text-[11.5px] text-fg-subtle">{hint}</div> : null}
    </div>
  );
}

export function Alert({ tone, children }: { tone: "danger" | "warning"; children: React.ReactNode }) {
  return (
    <div role="alert" className={["mt-3 flex items-start gap-2 rounded-[8px] px-3 py-2 text-[12.5px]", tone === "danger" ? "bg-danger-soft text-danger" : "text-fg"].join(" ")}>
      <CircleAlert size={14} className="mt-px shrink-0" /> <span className="min-w-0 break-words">{children}</span>
    </div>
  );
}
