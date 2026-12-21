// Update pack (WP-69): choose the new release folder (preflight), the version, then stage the
// update as the `update` job (the catalog does not change; progress in the status bar), review
// the staged report (file classes, asset counts, sub-packs, attention items with the tombstone
// gate to accept per sub-pack, impact on registered projects), and Apply (with the accepted
// slugs, optionally pointing the pack at the new folder, then analyze, thumbnails and classify)
// or Discard. Everything goes through the backend's pack-update commands; no CLI subprocess.
// WP-71U: the preflight's license detection pre-fills a license (and its file) to record with the
// update, with the "detected from <file> — check" note; it is sent only after Apply, with
// `setPackLicense` once the new release is committed (the file must be in the applied release).
import { CircleAlert, ClipboardList, FolderOpen, FolderSearch, LoaderCircle, RefreshCcwDot, Trash2, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorMessage } from "../api/errors";
import type { JobStatus, SetLicenseResult, StagedUpdate, UpdatePreflight } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText, formatCount } from "../lib/format";
import { formatBytes, packStage, releaseLabel, seqProblem, updateVersionProblem } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { Alert } from "./AddPackDialog";
import { btnGhost, btnOutline, btnPrimary, inputCls, labelCls, Modal } from "./Modal";
import { DetectedNote, LicenseFiles, licenseFileProblem, licenseIdProblem, licensePrefill, type LicensePrefill } from "./PackLicenseDialog";

/** A license to record after Apply (chosen at the preflight). */
interface PendingLicense {
  id: string;
  file: string;
  prefill: LicensePrefill | null;
  /** Still wanted (the report's checkbox). */
  record: boolean;
}

export function UpdatePackDialog() {
  const open = useDialogs((s) => s.update);
  if (!open) return null;
  return <Dialog initialPack={open.pack} initialDir={open.dir} />;
}

type Phase = "choose" | "staging" | "report" | "applying" | "done";

function Dialog({ initialPack, initialDir }: { initialPack: string | null; initialDir: string }) {
  const close = useDialogs((s) => s.closeUpdate);
  const packs = useApp((s) => s.state?.catalog?.packs);
  const job = useApp((s) => s.jobs.find((j) => j.job === "update"));
  const [pack, setPack] = useState<string>(initialPack ?? "");
  const [phase, setPhase] = useState<Phase>("choose");
  const [staged, setStaged] = useState<StagedUpdate | null>(null);
  const [loadingStaged, setLoadingStaged] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [license, setLicense] = useState<PendingLicense | null>(null);
  const [licenseResult, setLicenseResult] = useState<SetLicenseResult | null>(null);
  const [licenseError, setLicenseError] = useState<string | null>(null);
  const prevJob = useRef<JobStatus | undefined>(job);
  const licenseRef = useRef(license);
  licenseRef.current = license;

  const loadStaged = useCallback(async (p: string) => {
    if (!p) return null;
    setLoadingStaged(true);
    try {
      const r = await backend().getStagedUpdate(p);
      setStaged(r);
      return r;
    } catch (e) {
      setError(errorMessage(e));
      return null;
    } finally {
      setLoadingStaged(false);
    }
  }, []);

  // On open and on a pack change: a running update of this pack, else its staged report.
  useEffect(() => {
    setError(null);
    setStaged(null);
    if (!pack) return;
    const j = useApp.getState().jobs.find((x) => x.job === "update");
    if (j?.state === "running" && j.pack === pack) {
      setPhase(["walk", "hash", "refs"].includes(j.message ?? "") ? "staging" : "applying");
      return;
    }
    void loadStaged(pack).then((r) => setPhase(r ? "report" : "choose"));
  }, [pack, loadStaged]);

  // Follow the update job: staged -> report; applied -> done; failed -> say so.
  useEffect(() => {
    const before = prevJob.current;
    prevJob.current = job;
    if (!job || job.pack !== pack || before?.state !== "running" || job.state === "running") return;
    const msg = job.message ?? "";
    if (job.state === "done" && msg.startsWith("staged ")) {
      void loadStaged(pack).then((r) => setPhase(r ? "report" : "choose"));
    } else if (job.state === "done") {
      setResult(msg);
      setStaged(null);
      setPhase("done");
      // Apply was the confirmation: record the license now that the new release is committed.
      const l = licenseRef.current;
      if (l?.record && l.id.trim()) {
        backend()
          .setPackLicense({ pack, license: { id: l.id.trim(), ...(l.file.trim() ? { file: l.file.trim() } : {}) } })
          .then((r) => {
            setLicenseResult(r);
            if (r.changed) void useApp.getState().refresh();
          })
          .catch((e) => setLicenseError(errorMessage(e)));
      }
    } else {
      setError(msg || (job.state === "canceled" ? "Canceled." : "The update failed."));
      void loadStaged(pack).then((r) => setPhase(r ? "report" : "choose"));
    }
  }, [job, pack, loadStaged]);

  const packInfo = packs?.find((p) => p.pack === pack) ?? null;
  const title = packInfo ? `Update ${packInfo.title}` : "Update pack";

  return (
    <Modal label="Update pack" testId="update-pack-dialog" icon={<RefreshCcwDot size={15} className="shrink-0 text-fg-muted" />} title={title} onClose={close} width={phase === "report" ? 820 : 640} footer={null}>
      {!initialPack && phase === "choose" && (
        <div className="mb-3">
          <label className={labelCls} htmlFor="update-pack-select">
            Pack
          </label>
          <select id="update-pack-select" value={pack} onChange={(e) => setPack(e.target.value)} className={`${inputCls} mt-1`}>
            <option value="">Choose a pack…</option>
            {(packs ?? []).map((p) => (
              <option key={p.pack} value={p.pack}>
                {p.title} ({p.pack}, release {p.release})
              </option>
            ))}
          </select>
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
      {loadingStaged && <div className="skeleton mt-3 h-16 rounded-[8px] bg-tile" />}
      {!loadingStaged && pack && phase === "choose" && <Choose pack={pack} recorded={packInfo?.license ?? null} initialDir={initialDir} onStarted={(l) => (setError(null), setLicense(l), setPhase("staging"))} onClose={close} />}
      {phase === "staging" && <Running job={job} verb="Staging" note="The catalog does not change while staging. You can close this window and keep browsing; the report waits under Packs → Review." onClose={close} />}
      {phase === "applying" && <Running job={job} verb="Applying" note="The new release is committed first; analysis, thumbnails and classification follow and the gallery updates once more at the end." onClose={close} />}
      {phase === "report" && staged && (
        <Report
          r={staged}
          license={license}
          onLicense={setLicense}
          onApplied={() => (setError(null), setPhase("applying"))}
          onDiscarded={() => {
            setStaged(null);
            setPhase("choose");
          }}
          onClose={close}
        />
      )}
      {phase === "done" && (
        <div data-testid="update-done">
          <div className="rounded-[8px] border border-line bg-surface-2 px-3 py-2 text-[12.5px] text-fg">{result}</div>
          {licenseResult && (
            <div className="mt-2 rounded-[8px] border border-line px-3 py-2 text-[12.5px] text-fg" data-testid="update-license-result">
              {licenseResult.changed ? `License ${licenseResult.after?.id ?? ""} recorded${licenseResult.after?.file ? ` (file ${licenseResult.after.file})` : ""}.` : `License ${licenseResult.after?.id ?? ""} was already recorded.`}
              {licenseResult.warnings.map((w, i) => (
                <div key={i} className="mt-1 text-[12px] text-warning">
                  {clipText(w, 400)}
                </div>
              ))}
            </div>
          )}
          {licenseError && <Alert tone="danger">The update was applied, but the license was not recorded: {licenseError} Set it under Packs → Edit….</Alert>}
          <Footer>
            <button type="button" onClick={close} className={btnPrimary}>
              Close
            </button>
          </Footer>
        </div>
      )}
    </Modal>
  );
}

/** The dialog's own footer row (phases differ in their buttons). */
function Footer({ children, left }: { children: React.ReactNode; left?: React.ReactNode }) {
  return (
    <div className="sticky bottom-[-16px] -mx-4 -mb-4 mt-4 flex min-h-12 items-center justify-end gap-2 border-t border-line bg-elevated px-4 py-2">
      {left && <span className="mr-auto">{left}</span>}
      {children}
    </div>
  );
}

// ---- choose the folder and version -----------------------------------------------------------

function Choose({ pack, recorded, initialDir, onStarted, onClose }: { pack: string; recorded: string | null; initialDir: string; onStarted: (license: PendingLicense | null) => void; onClose: () => void }) {
  const desktop = backend().kind === "tauri";
  const [dir, setDir] = useState(initialDir);
  const [pf, setPf] = useState<UpdatePreflight | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [version, setVersion] = useState("");
  const [seq, setSeq] = useState("");
  const [rescan, setRescan] = useState(false);
  const [advanced, setAdvanced] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lic, setLic] = useState({ id: "", file: "" });
  const n = useRef(0);

  const check = useCallback(
    async (path: string) => {
      const p = path.trim();
      if (!p) return;
      const mine = ++n.current;
      setChecking(true);
      setCheckError(null);
      setPf(null);
      setError(null);
      try {
        const r = await backend().preflightUpdate(pack, p);
        if (mine !== n.current) return;
        setPf(r);
        setVersion(r.suggestedVersion ?? "");
        const pre = licensePrefill(r.license);
        setLic({ id: pre?.id ?? "", file: pre?.file ?? "" });
        if (r.suggestedVersion && !r.suggestedAfterCurrent) setAdvanced(true);
      } catch (e) {
        if (mine === n.current) setCheckError(errorMessage(e));
      } finally {
        if (mine === n.current) setChecking(false);
      }
    },
    [pack],
  );

  useEffect(() => {
    if (initialDir.trim()) void check(initialDir);
  }, [initialDir, check]);

  const browse = async () => {
    try {
      const p = await backend().pickFolder("Choose the folder of the new release");
      if (p) {
        setDir(p);
        void check(p);
      }
    } catch (e) {
      setCheckError(errorMessage(e));
    }
  };

  const vProblem = pf ? updateVersionProblem(version, pf.currentRelease, seq) : null;
  const sProblem = pf ? seqProblem(seq, pf.currentSeq) : null;
  const prefill = useMemo(() => licensePrefill(pf?.license), [pf]);
  const licProblem = lic.id.trim() ? licenseIdProblem(lic.id) : null;
  const fileProblem = licenseFileProblem(lic.file) ?? (lic.file.trim() && !lic.id.trim() ? "Enter the license to record its file." : null);
  const canStage = !!pf && !pf.blocked && !vProblem && !sProblem && !licProblem && !fileProblem && !busy && !checking;

  const stage = async () => {
    if (!pf || !canStage) return;
    setBusy(true);
    setError(null);
    try {
      await backend().stageUpdate({ pack, dir: pf.folder, version: version.trim(), seq: seq.trim() ? Number(seq.trim()) : null, rescan });
      // Only a license that changes something is carried to Apply.
      const id = lic.id.trim();
      const wanted = !!id && (id !== recorded || !!lic.file.trim());
      onStarted(wanted ? { id, file: lic.file.trim(), prefill, record: true } : null);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div data-testid="update-choose">
      <p className="mb-3 text-[12.5px] text-fg-muted">Choose the folder of the new release. Assetarium compares it with the current release and shows what changes before anything is committed. Nothing is written into the folder.</p>
      <label className={labelCls} htmlFor="update-dir">
        New release folder
      </label>
      <div className="mt-1 flex gap-2">
        <input
          id="update-dir"
          value={dir}
          onChange={(e) => {
            setDir(e.target.value);
            setPf(null);
          }}
          onKeyDown={(e) => e.key === "Enter" && void check(dir)}
          placeholder="C:\resources\game-assets\<new release folder>"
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
        <div data-testid="update-preflight" data-blocked={pf.blocked || undefined}>
          <div className="mt-3 rounded-[8px] border border-line bg-surface-2 px-3 py-2">
            <div className="truncate font-mono text-[11.5px] text-fg-subtle" title={pf.folder}>
              {pf.folder}
            </div>
            <div className="mt-0.5 text-[12.5px] text-fg tnum">
              {pf.complete ? `${formatCount(pf.files)} files · ${formatBytes(pf.bytes)}` : `at least ${formatCount(pf.files)} files`}
              <span className="text-fg-subtle"> · current release {pf.currentRelease} (sequence {pf.currentSeq})</span>
            </div>
            {pf.currentRoot && (
              <div className="mt-0.5 truncate text-[11.5px] text-fg-subtle" title={pf.currentRoot}>
                Current folder: <span className="font-mono">{pf.currentRoot}</span>
              </div>
            )}
          </div>
          {pf.notes.length > 0 && (
            <ul className="mt-2 space-y-1.5">
              {pf.notes.map((nt, i) => (
                <li key={i} data-note={nt.code} className={["flex items-start gap-2 rounded-[8px] px-3 py-2 text-[12.5px]", nt.blocking ? "bg-danger-soft text-danger" : "bg-[color-mix(in_srgb,var(--warning)_12%,transparent)] text-fg"].join(" ")}>
                  {nt.blocking ? <CircleAlert size={14} className="mt-px shrink-0" /> : <TriangleAlert size={14} className="mt-px shrink-0 text-warning" />}
                  <span className="min-w-0">{nt.message}</span>
                </li>
              ))}
            </ul>
          )}
          {!pf.blocked && (
            <div className="mt-4 grid grid-cols-2 gap-x-3 gap-y-3">
              <div>
                <div className={labelCls}>New version (optional)</div>
                <input aria-label="New version" value={version} onChange={(e) => setVersion(e.target.value)} placeholder="no version" spellCheck={false} className={`${inputCls} mt-1 font-mono`} />
                {vProblem ? <div className="mt-1 text-[11.5px] text-danger">{vProblem}</div> : <div className="mt-1 text-[11.5px] text-fg-subtle">{!version.trim() ? `No version: recorded as a release after ${releaseLabel(pf.currentRelease)}.` : pf.suggestedVersion && version.trim() === pf.suggestedVersion ? "Suggested from the folder name." : `After ${releaseLabel(pf.currentRelease)}.`}</div>}
              </div>
              <div className="flex items-end pb-5">
                <button type="button" onClick={() => setAdvanced(!advanced)} aria-expanded={advanced} className="text-[12px] text-accent hover:underline">
                  {advanced ? "Hide advanced" : "Advanced…"}
                </button>
              </div>
              {(prefill || (pf.license && pf.license.candidates.length > 0)) && (
                <div className="col-span-2 space-y-2" data-testid="update-license">
                  <LicenseFiles det={pf.license} onUseFile={(path) => setLic((l) => ({ ...l, file: path }))} />
                  <div className="grid grid-cols-2 gap-x-3">
                    <div>
                      <div className={labelCls}>License to record with this release (optional)</div>
                      <input aria-label="License" value={lic.id} onChange={(e) => setLic((l) => ({ ...l, id: e.target.value }))} placeholder={recorded ?? "CC0-1.0"} spellCheck={false} className={`${inputCls} mt-1 font-mono`} />
                      {licProblem ? <div className="mt-1 text-[11.5px] text-danger">{licProblem}</div> : <div className="mt-1 text-[11.5px] text-fg-subtle">{recorded ? `Recorded now: ${recorded}.` : "No license is recorded for this pack."} Recorded when you apply.</div>}
                    </div>
                    <div>
                      <div className={labelCls}>License file (in the new release)</div>
                      <input aria-label="License file" value={lic.file} onChange={(e) => setLic((l) => ({ ...l, file: e.target.value }))} placeholder="License.txt" spellCheck={false} className={`${inputCls} mt-1 font-mono`} />
                      {fileProblem && <div className="mt-1 text-[11.5px] text-danger">{fileProblem}</div>}
                    </div>
                  </div>
                  <DetectedNote prefill={prefill} id={lic.id} file={lic.file} />
                </div>
              )}
              {advanced && (
                <>
                  <div>
                    <div className={labelCls}>Sequence number (optional)</div>
                    <input aria-label="Sequence number" value={seq} onChange={(e) => setSeq(e.target.value)} placeholder={`automatic (${pf.currentSeq + 1})`} spellCheck={false} className={`${inputCls} mt-1 font-mono`} />
                    {sProblem ? <div className="mt-1 text-[11.5px] text-danger">{sProblem}</div> : <div className="mt-1 text-[11.5px] text-fg-subtle">Only for a version label that sorts before {pf.currentRelease}.</div>}
                  </div>
                  <label className="flex items-center gap-2 self-center text-[12.5px] text-fg">
                    <input type="checkbox" checked={rescan} onChange={(e) => setRescan(e.target.checked)} className="accent-[var(--accent)]" />
                    List the folder again (forget the saved walk)
                  </label>
                </>
              )}
            </div>
          )}
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
      <Footer>
        <button type="button" onClick={onClose} className={btnGhost}>
          Cancel
        </button>
        <button type="button" disabled={!canStage} onClick={() => void stage()} className={btnPrimary} data-testid="update-stage">
          {busy ? <LoaderCircle size={13} className="spin" /> : <RefreshCcwDot size={13} />} Stage update
        </button>
      </Footer>
    </div>
  );
}

// ---- job progress -----------------------------------------------------------------------------

function Running({ job, verb, note, onClose }: { job: JobStatus | undefined; verb: string; note: string; onClose: () => void }) {
  const pct = job && job.total > 0 ? Math.round((job.done / job.total) * 100) : null;
  return (
    <div data-testid="update-running">
      <div className="flex items-center gap-2 text-[13px] text-fg">
        <LoaderCircle size={14} className="spin text-accent" />
        {verb} {job?.pack ?? ""} · {packStage(job?.message)}
        {job && job.total > 0 ? (
          <span className="text-fg-muted tnum">
            {formatCount(job.done)} / {formatCount(job.total)}
          </span>
        ) : job && job.done > 0 ? (
          <span className="text-fg-muted tnum">{formatCount(job.done)} found</span>
        ) : null}
      </div>
      <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-tile">
        <div className={["h-full rounded-full bg-accent transition-[width] duration-200", pct === null ? "w-1/4 animate-pulse" : ""].join(" ")} style={pct === null ? undefined : { width: `${pct}%` }} />
      </div>
      <p className="mt-3 text-[12px] text-fg-muted">{note} Canceling keeps the work done so far; starting again resumes.</p>
      <Footer>
        <button type="button" onClick={() => void useApp.getState().cancelJob("update")} className={btnGhost}>
          Cancel {verb.toLowerCase()}
        </button>
        <button type="button" onClick={onClose} className={btnOutline}>
          Close (keeps running)
        </button>
      </Footer>
    </div>
  );
}

// ---- the staged report ------------------------------------------------------------------------

const ASSET_TILES: { key: keyof StagedUpdate["assets"]; label: string; tone?: string }[] = [
  { key: "unchanged", label: "unchanged" },
  { key: "moved", label: "moved" },
  { key: "changed", label: "changed", tone: "text-accent" },
  { key: "new", label: "new", tone: "text-success" },
  { key: "tombstoned", label: "tombstoned", tone: "text-danger" },
  { key: "revived", label: "revived" },
];

const FILE_ROWS: { key: keyof StagedUpdate["files"]; label: string }[] = [
  { key: "unchanged", label: "Unchanged" },
  { key: "movedSameKey", label: "Moved (same name)" },
  { key: "movedBlobOnly", label: "Moved (renamed)" },
  { key: "changed", label: "Changed" },
  { key: "new", label: "New" },
  { key: "removed", label: "Removed" },
  { key: "ignored", label: "Ignored" },
];

const SIGNAL: Record<string, string> = { new: "new sub-pack", root: "pack root", gone: "folder gone" };

function signalText(s: string): string {
  if (SIGNAL[s]) return SIGNAL[s];
  const m = /^(blob|keys):(\d\.\d+)$/.exec(s);
  if (m) return `${m[1] === "blob" ? "same files" : "same names"} ${Math.round(Number(m[2]) * 1000) / 10}%`;
  return s;
}

function Report({ r, license, onLicense, onApplied, onDiscarded, onClose }: { r: StagedUpdate; license: PendingLicense | null; onLicense: (l: PendingLicense | null) => void; onApplied: () => void; onDiscarded: () => void; onClose: () => void }) {
  const [accepted, setAccepted] = useState<Set<string>>(new Set());
  const canRelink = r.sourceKind === "folder" && r.sourcePath !== r.currentRoot;
  const [relink, setRelink] = useState(canRelink);
  const [chain, setChain] = useState(true);
  const [busy, setBusy] = useState<"apply" | "discard" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pending = r.blockingSubpacks.filter((s) => !accepted.has(s));
  const canApply = !r.stale && pending.length === 0 && !busy;
  const files = useMemo(() => FILE_ROWS.map((f) => ({ ...f, n: r.files[f.key] })), [r]);
  const fileTotal = r.files.unchanged + r.files.movedSameKey + r.files.movedBlobOnly + r.files.changed + r.files.new;
  const extraFiles = (["unindexable", "unreadable", "keyCollision", "refsMissing"] as const).filter((k) => r.files[k] > 0);

  const toggle = (slug: string, on: boolean) =>
    setAccepted((s) => {
      const n = new Set(s);
      if (on) n.add(slug);
      else n.delete(slug);
      return n;
    });

  const apply = async () => {
    if (!canApply) return;
    setBusy("apply");
    setError(null);
    try {
      await backend().applyUpdate({ pack: r.pack, version: r.to, acceptTombstones: [...accepted], relink: canRelink && relink, chain });
      onApplied();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  };
  const discard = async () => {
    setBusy("discard");
    setError(null);
    try {
      await backend().discardUpdate(r.pack, r.to);
      toast.info(`Staged update ${r.to} discarded`, "The catalog was not changed.");
      void useApp.getState().refresh();
      onDiscarded();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div data-testid="update-report">
      <div className="flex items-baseline gap-2">
        <span className="text-[15px] font-semibold text-fg">
          {r.from} → {r.to}
        </span>
        <span className="text-[12px] text-fg-subtle">sequence {r.seq} · staged, not applied</span>
      </div>
      <div className="mt-0.5 truncate text-[11.5px] text-fg-subtle" title={r.sourcePath}>
        From {r.sourceKind === "listing" ? "listing" : "folder"} <span className="font-mono">{r.sourcePath}</span>
      </div>
      {r.stale && (
        <Alert tone="danger">
          The catalog changed since this update was staged ({r.stale.replace(/_/g, " ")} differs), so it cannot be applied. Discard it and stage again.
        </Alert>
      )}

      <Section title="Assets">
        <div className="grid grid-cols-6 gap-2" data-testid="report-assets">
          {ASSET_TILES.map((t) => (
            <div key={t.key} className="rounded-[8px] border border-line bg-surface-2 px-2.5 py-1.5">
              <div className={`text-[16px] font-semibold tnum ${r.assets[t.key] > 0 && t.tone ? t.tone : "text-fg"}`}>{formatCount(r.assets[t.key])}</div>
              <div className="text-[11px] text-fg-muted">{t.label}</div>
            </div>
          ))}
        </div>
        <div className="mt-1.5 text-[12px] text-fg-muted">
          {formatCount(r.reclassify)} {r.reclassify === 1 ? "asset goes" : "assets go"} to classification (new, changed and revived). Tombstoned assets keep their IDs and stop appearing in searches.
        </div>
      </Section>

      <Section title={`Files (${formatCount(fileTotal)} in the new release)`}>
        <div className="grid grid-cols-7 gap-x-3 gap-y-0.5 text-[12px]" data-testid="report-files">
          {files.map((f) => (
            <div key={f.key}>
              <div className="text-fg tnum">{formatCount(f.n)}</div>
              <div className="text-[11px] text-fg-subtle">{f.label}</div>
            </div>
          ))}
        </div>
        {extraFiles.length > 0 && <div className="mt-1 text-[11.5px] text-warning">{extraFiles.map((k) => `${formatCount(r.files[k])} ${k.replace(/([A-Z])/g, " $1").toLowerCase()}`).join(" · ")}</div>}
      </Section>

      <Section title={`Sub-packs (${r.subpacks.length})`}>
        <table className="w-full table-fixed border-collapse text-[12px]" data-testid="report-subpacks">
          <thead>
            <tr className="text-left text-[10.5px] tracking-wide text-fg-subtle uppercase">
              <th className="w-[34%] pb-1 font-semibold">Sub-pack</th>
              <th className="w-[28%] pb-1 font-semibold">Folder</th>
              <th className="w-[18%] pb-1 font-semibold">Match</th>
              <th className="pb-1 text-right font-semibold">Tombstoned</th>
            </tr>
          </thead>
          <tbody>
            {r.subpacks.map((s) => (
              <tr key={s.slug} data-slug={s.slug} data-gate={s.gate || undefined} className={["border-t border-line", s.gate ? "bg-danger-soft" : ""].join(" ")}>
                <td className="truncate py-1 pr-2 font-mono text-[11.5px] text-fg" title={s.slug}>
                  {s.slug}
                </td>
                <td className="truncate py-1 pr-2 text-fg-muted" title={s.folder ?? ""}>
                  {s.folder ?? "—"}
                </td>
                <td className="py-1 text-fg-muted">{signalText(s.signal)}</td>
                <td className={`py-1 text-right tnum ${s.gate ? "font-medium text-danger" : "text-fg-muted"}`}>
                  {s.activeBefore > 0 ? `${formatCount(s.tombstoned)} of ${formatCount(s.activeBefore)}` : "—"}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Section>

      <Section title={`Needs attention (${formatCount(r.attentionTotal)})`}>
        {r.attention.length === 0 ? (
          <div className="text-[12px] text-fg-subtle">Nothing.</div>
        ) : (
          <ul className="space-y-1" data-testid="report-attention">
            {r.attention.map((a, i) => {
              const gate = a.blocking && a.code === "tombstone_gate" && a.subpack;
              return (
                <li key={i} data-code={a.code} data-blocking={a.blocking || undefined} className={["flex items-start gap-2 rounded-[7px] px-2.5 py-1.5 text-[12px]", a.blocking ? "border border-[color-mix(in_srgb,var(--danger)_45%,transparent)] bg-danger-soft text-danger" : "bg-surface-2 text-fg"].join(" ")}>
                  {a.blocking ? <CircleAlert size={13} className="mt-px shrink-0" /> : <TriangleAlert size={13} className="mt-px shrink-0 text-fg-subtle" />}
                  <div className="min-w-0 flex-1">
                    <div className="break-words">
                      {a.subpack && <span className="font-mono text-[11.5px]">{clipText(a.subpack, 80)}: </span>}
                      {clipText(a.reason, 400)}
                      {a.asset && <span className="ml-1.5 font-mono text-[11px] opacity-75">{a.asset}</span>}
                    </div>
                    {a.detail && <div className="mt-0.5 break-words text-[11.5px] opacity-80">{clipText(a.detail, 400)}</div>}
                    {gate && (
                      <label className="mt-1 flex items-center gap-2 text-[12px] font-medium text-fg">
                        <input type="checkbox" aria-label={`Accept tombstones in ${a.subpack}`} checked={accepted.has(a.subpack!)} onChange={(e) => toggle(a.subpack!, e.target.checked)} className="accent-[var(--danger)]" />
                        Accept: tombstone these assets of {a.subpack} (their IDs are kept; projects that use them are listed below)
                      </label>
                    )}
                  </div>
                </li>
              );
            })}
            {r.attentionTotal > r.attention.length && <li className="text-[11.5px] text-fg-subtle">… and {formatCount(r.attentionTotal - r.attention.length)} more (all in the staged report.json)</li>}
          </ul>
        )}
      </Section>

      <Section title="Registered projects">
        {r.impactTotal === 0 ? (
          <div className="text-[12px] text-fg-subtle">No locked asset of a registered project is affected.</div>
        ) : (
          <>
            <div className="text-[12px] text-fg">
              {formatCount(r.impactTotal)} locked {r.impactTotal === 1 ? "asset" : "assets"} in {formatCount(r.impactProjects)} {r.impactProjects === 1 ? "project" : "projects"} change with this release:
            </div>
            <ul className="mt-1 max-h-28 space-y-0.5 overflow-y-auto text-[11.5px]" data-testid="report-impact">
              {r.impact.map((m, i) => (
                <li key={i} className="flex gap-2">
                  <span className={m.status === "tombstoned" ? "w-20 shrink-0 text-danger" : "w-20 shrink-0 text-fg-muted"}>{m.status}</span>
                  <span className="shrink-0 font-mono text-fg">{m.asset}</span>
                  <span className="text-fg-subtle">{m.format}</span>
                  <span className="truncate text-fg-subtle" title={m.project}>
                    {m.project}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
      </Section>

      <div className="mt-4 space-y-1.5">
        {canRelink && (
          <label className="flex items-start gap-2 text-[12.5px] text-fg">
            <input type="checkbox" aria-label="Point the pack at the new folder" checked={relink} onChange={(e) => setRelink(e.target.checked)} className="mt-0.5 accent-[var(--accent)]" />
            <span>
              Point the pack at the new folder <span className="font-mono text-[11.5px] text-fg-muted">{clipText(r.sourcePath, 120)}</span>
              <span className="block text-[11.5px] text-fg-subtle">{r.currentRoot ? `Now: ${clipText(r.currentRoot, 120)}. Previews and imports read the files of the current release from the pack's folder.` : "The pack has no folder on this machine yet; without one its assets cannot be previewed or imported."}</span>
            </span>
          </label>
        )}
        {license && (
          <div className="space-y-1.5" data-testid="update-report-license">
            <label className="flex items-start gap-2 text-[12.5px] text-fg">
              <input type="checkbox" aria-label="Record the license" checked={license.record} onChange={(e) => onLicense({ ...license, record: e.target.checked })} className="mt-0.5 accent-[var(--accent)]" />
              <span>
                Record the license <span className="font-mono">{clipText(license.id, 64)}</span>
                {license.file && (
                  <>
                    {" "}
                    (file <span className="font-mono">{clipText(license.file, 120)}</span>)
                  </>
                )}{" "}
                once the release is applied
              </span>
            </label>
            {license.record && <DetectedNote prefill={license.prefill} id={license.id} file={license.file} />}
          </div>
        )}
        <label className="flex items-center gap-2 text-[12.5px] text-fg">
          <input type="checkbox" aria-label="Then analyze, render thumbnails and classify" checked={chain} onChange={(e) => setChain(e.target.checked)} className="accent-[var(--accent)]" />
          Then analyze, render thumbnails and classify the new and changed assets
        </label>
      </div>
      {error && <Alert tone="danger">{error}</Alert>}
      <Footer
        left={
          <button type="button" disabled={!!busy} onClick={() => void discard()} className={`${btnGhost} inline-flex items-center gap-1.5 text-danger hover:text-danger`} data-testid="update-discard">
            {busy === "discard" ? <LoaderCircle size={13} className="spin" /> : <Trash2 size={13} />} Discard staged update
          </button>
        }
      >
        {pending.length > 0 && !r.stale && <span className="text-[12px] text-danger">Accept {pending.length === 1 ? "the blocking sub-pack" : `${pending.length} blocking sub-packs`} to apply</span>}
        <button type="button" onClick={onClose} className={btnGhost}>
          Close
        </button>
        <button type="button" disabled={!canApply} onClick={() => void apply()} className={btnPrimary} data-testid="update-apply">
          {busy === "apply" ? <LoaderCircle size={13} className="spin" /> : <ClipboardList size={13} />} Apply {r.to}
        </button>
      </Footer>
    </div>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="mt-4">
      <h3 className="mb-1.5 text-[11px] font-semibold tracking-wide text-fg-subtle uppercase">{title}</h3>
      {children}
    </section>
  );
}
