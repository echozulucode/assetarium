// Pack license (WP-71U, contract v5 §19.24.3): Packs → Edit… shows the recorded license and what
// the backend detected in the pack folder, and sets, changes or clears it with `setPackLicense`
// (pack.yaml in the catalog; the catalog then has an uncommitted change). Also the pieces the
// preflights share (Add pack, Add from listing, Update): the pre-fill from the backend's
// detection and the "detected from <file> — check" note. Nothing here guesses a license: the
// backend's `LicenseDetection` is the only source, and an ambiguous result pre-fills nothing.
import { FileText, LoaderCircle, RefreshCcwDot, Scale, ScanSearch, Trash2, TriangleAlert } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { errorMessage } from "../api/errors";
import type { CommitToRepo, LicenseDetection, LicenseInfo, PackLicenseReport, SetLicenseResult } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText, clipTitle } from "../lib/format";
import { formatBytes } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { Alert, Field } from "./AddPackDialog";
import { btnGhost, btnOutline, btnPrimary, inputCls, labelCls, Modal } from "./Modal";

// ---- shared with the preflights ----------------------------------------------------------------

export interface LicensePrefill {
  id: string;
  /** Pack-relative file the suggestion came from ("" when the backend named none). */
  file: string;
}

/** The backend's unambiguous suggestion, or null (no suggestion, or the files disagree). */
export function licensePrefill(det: LicenseDetection | null | undefined): LicensePrefill | null {
  if (!det || det.ambiguous || !det.suggested) return null;
  return { id: det.suggested, file: det.suggestedFile ?? "" };
}

/** §19.24.3: what `set_pack_license` accepts (the backend checks again). */
export function licenseIdProblem(id: string): string | null {
  const s = id.trim();
  if (!s) return "Enter an SPDX identifier such as CC0-1.0.";
  if (/^[A-Za-z0-9][A-Za-z0-9.+-]{0,63}$/.test(s) || /^LicenseRef-[A-Za-z0-9.-]{1,64}$/.test(s)) return null;
  return "Use one SPDX identifier such as CC0-1.0, or LicenseRef-<name> for a custom license.";
}

/** A pack-relative path with `/` separators (the backend checks it is a file of the release). */
export function licenseFileProblem(file: string): string | null {
  const s = file.trim();
  if (!s) return null;
  if (s.length > 512) return "The path is too long.";
  if (/^[A-Za-z]:/.test(s) || s.startsWith("/") || s.includes("\\")) return "Give the path inside the pack, with / separators (e.g. License.txt).";
  if (s.split("/").some((p) => p === ".." || p === "." || p === "")) return "Give the path inside the pack, without . or .. parts.";
  return null;
}

/** The visible note next to a pre-filled license; shown while the fields still hold the suggestion. */
export function DetectedNote({ prefill, id, file }: { prefill: LicensePrefill | null; id: string; file?: string }) {
  if (!prefill || id.trim() !== prefill.id || (file !== undefined && file.trim() !== prefill.file)) return null;
  return (
    <div data-testid="license-detected" className="flex items-start gap-1.5 rounded-[7px] bg-[color-mix(in_srgb,var(--warning)_12%,transparent)] px-2.5 py-1.5 text-[12px] text-fg">
      <ScanSearch size={13} className="mt-px shrink-0 text-warning" />
      <span className="min-w-0 break-words">
        Detected from <span className="font-mono">{prefill.file ? clipText(prefill.file, 160) : "the pack folder"}</span> — check. Open the file and confirm it before you add or apply.
      </span>
    </div>
  );
}

/** What the backend found: each candidate file, its kind and suggestion; the evidence is shown as data. */
export function LicenseFiles({ det, source = "folder", onUseFile }: { det: LicenseDetection | null | undefined; source?: "folder" | "listing"; onUseFile?: (path: string) => void }) {
  if (!det) return null;
  const many = det.candidates.length;
  return (
    <div data-testid="license-files" data-ambiguous={det.ambiguous || undefined} className="rounded-[8px] border border-line px-3 py-2 text-[12px]">
      <div className="flex items-center gap-1.5 text-fg-muted">
        <Scale size={13} className="shrink-0" />
        {many === 0 ? (source === "listing" ? "The listing names no license file." : "No license file was found near the pack root.") : source === "listing" ? `License files named in the listing (${many}):` : `License files (${many}${det.complete ? "" : ", search stopped early"}):`}
      </div>
      {many > 0 && (
        <ul className="mt-1 space-y-1">
          {det.candidates.map((c) => (
            <li key={c.path} data-license-file={c.path} className="flex items-start gap-2">
              <FileText size={12} className="mt-[3px] shrink-0 text-fg-subtle" />
              <div className="min-w-0 flex-1">
                <span className="font-mono text-[11.5px] text-fg" title={clipTitle(c.path)}>
                  {clipText(c.path, 160)}
                </span>
                <span className="text-fg-subtle">
                  {" "}
                  · {c.kind === "readme" ? "read-me" : c.kind === "pdf" ? "PDF, not read" : "license"} · {formatBytes(c.bytes)}
                  {c.suggested ? (
                    <>
                      {" "}
                      · looks like <span className="font-mono text-fg-muted">{clipText(c.suggested, 64)}</span>
                    </>
                  ) : null}
                </span>
                {c.evidence && <div className="truncate text-[11px] text-fg-subtle italic" title={clipTitle(c.evidence)}>“{clipText(c.evidence, 160)}”</div>}
              </div>
              {onUseFile && (
                <button type="button" onClick={() => onUseFile(c.path)} className="focus-ring shrink-0 rounded-[6px] border border-line bg-surface px-2 py-0.5 text-[11px] text-fg hover:bg-surface-2">
                  Use file
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {det.ambiguous && (
        <div data-testid="license-ambiguous" className="mt-1.5 flex items-start gap-1.5 text-warning">
          <TriangleAlert size={13} className="mt-px shrink-0" /> These files disagree, so nothing was filled in. Read them and enter the license yourself.
        </div>
      )}
      {!det.ambiguous && !det.suggested && many > 0 && <div className="mt-1.5 text-fg-subtle">{source === "listing" ? "A listing has names only: check the file and enter its license." : "No license was recognized in these files: read them and enter the license yourself."}</div>}
    </div>
  );
}

// ---- Packs → Edit… -----------------------------------------------------------------------------

type Commit = "" | CommitToRepo;

interface Form {
  id: string;
  file: string;
  /** "" keeps the recorded value (`forbidden` for a new license). */
  commit: Commit;
}

const sameAsCurrent = (f: Form, cur: LicenseInfo | undefined) => !!cur && f.id.trim() === cur.id && f.file.trim() === (cur.file ?? "") && (f.commit === "" || f.commit === cur.commitToRepo);

export function PackLicenseDialog({ pack, title, onClose }: { pack: string; title: string; onClose: () => void }) {
  const [report, setReport] = useState<PackLicenseReport | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [form, setForm] = useState<Form>({ id: "", file: "", commit: "" });
  const [prefill, setPrefill] = useState<LicensePrefill | null>(null);
  const [busy, setBusy] = useState<"save" | "clear" | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<SetLicenseResult | null>(null);

  useEffect(() => {
    let live = true;
    backend()
      .getPackLicense(pack)
      .then((r) => {
        if (!live) return;
        setReport(r);
        const p = licensePrefill(r.detection);
        setPrefill(p);
        // No license recorded: start from the detection (the user still presses Save).
        if (r.current) setForm({ id: r.current.id, file: r.current.file ?? "", commit: "" });
        else if (p) setForm({ id: p.id, file: p.file, commit: "" });
      })
      .catch((e) => live && setLoadError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [pack]);

  const cur = report?.current;
  const problems = useMemo(() => ({ id: licenseIdProblem(form.id), file: licenseFileProblem(form.file) }), [form]);
  const canSave = !!report && !problems.id && !problems.file && !busy && !sameAsCurrent(form, cur);
  const differs = !!prefill && !!cur && (prefill.id !== cur.id || (prefill.file && prefill.file !== (cur.file ?? "")));
  const set = <K extends keyof Form>(k: K, v: Form[K]) => setForm((f) => ({ ...f, [k]: v }));

  const send = async (clear: boolean) => {
    setBusy(clear ? "clear" : "save");
    setError(null);
    try {
      const r = await backend().setPackLicense(clear ? { pack } : { pack, license: { id: form.id.trim(), ...(form.file.trim() ? { file: form.file.trim() } : {}), ...(form.commit ? { commitToRepo: form.commit } : {}) } });
      setResult(r);
      // The pack list in the app state carries the license id (the Packs list refetches itself).
      if (r.changed) void useApp.getState().refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
      setConfirmClear(false);
    }
  };

  const footer = result ? (
    <button type="button" onClick={onClose} className={btnPrimary} data-testid="license-done">
      Back to packs
    </button>
  ) : (
    <>
      {cur &&
        (confirmClear ? (
          <span className="mr-auto flex items-center gap-1.5">
            <span className="text-[12px] text-danger">Remove the recorded license?</span>
            <button type="button" disabled={!!busy} onClick={() => void send(true)} className={`${btnGhost} text-danger hover:text-danger`} data-testid="license-clear-confirm">
              {busy === "clear" ? <LoaderCircle size={13} className="spin" /> : null} Remove
            </button>
            <button type="button" onClick={() => setConfirmClear(false)} className={btnGhost}>
              Keep
            </button>
          </span>
        ) : (
          <button type="button" disabled={!!busy} onClick={() => setConfirmClear(true)} className={`${btnGhost} mr-auto inline-flex items-center gap-1.5`} data-testid="license-clear">
            <Trash2 size={13} /> Clear license…
          </button>
        ))}
      <button type="button" onClick={onClose} className={btnGhost}>
        Cancel
      </button>
      <button type="button" disabled={!canSave} onClick={() => void send(false)} className={btnPrimary} data-testid="license-save">
        {busy === "save" ? <LoaderCircle size={13} className="spin" /> : <Scale size={13} />} Save license
      </button>
    </>
  );

  return (
    <Modal label="Pack license" testId="pack-license-dialog" icon={<Scale size={15} className="shrink-0 text-fg-muted" />} title={`License of ${clipText(title, 80)}`} onClose={onClose} width={640} footer={footer}>
      {loadError && <Alert tone="danger">{loadError}</Alert>}
      {!report && !loadError && <div className="skeleton h-24 rounded-[8px] bg-tile" />}
      {report && !result && (
        <div data-testid="license-edit">
          <div className="rounded-[8px] border border-line bg-surface-2 px-3 py-2 text-[12.5px]" data-testid="license-current">
            <div className={labelCls}>Recorded in the catalog (pack.yaml)</div>
            {cur ? <LicenseLine l={cur} /> : <div className="mt-0.5 text-warning">No license recorded. Assets of this pack show “license: not recorded”.</div>}
          </div>
          <div className="mt-3">
            {report.detection ? (
              <LicenseFiles det={report.detection} onUseFile={(p) => set("file", p)} />
            ) : (
              <div className="rounded-[8px] border border-dashed border-line px-3 py-2 text-[12px] text-fg-subtle">The pack folder is not available on this machine, so its license files cannot be read. You can still record a license.</div>
            )}
          </div>
          {differs && prefill && (
            <button type="button" onClick={() => setForm((f) => ({ ...f, id: prefill.id, file: prefill.file }))} className={`${btnOutline} mt-2`} data-testid="license-use-detected">
              <ScanSearch size={13} /> Use the detected {prefill.id}
              {prefill.file ? ` from ${clipText(prefill.file, 48)}` : ""}
            </button>
          )}
          <div className="mt-4 grid grid-cols-2 gap-x-3 gap-y-3">
            <Field label="License (SPDX)" problem={form.id ? problems.id : null} hint="One identifier, e.g. CC0-1.0 or LicenseRef-LimeZu.">
              <input aria-label="License" value={form.id} onChange={(e) => set("id", e.target.value)} placeholder="CC0-1.0" spellCheck={false} className={`${inputCls} font-mono`} />
            </Field>
            <Field label="License file (in the pack, optional)" problem={problems.file} hint="Must be a file of the current release.">
              <input aria-label="License file" value={form.file} onChange={(e) => set("file", e.target.value)} placeholder="License.txt" spellCheck={false} className={`${inputCls} font-mono`} />
            </Field>
            <div className="col-span-2">
              <DetectedNote prefill={prefill} id={form.id} file={form.file} />
            </div>
            <Field label="Asset files in game repositories" hint="Whether projects may commit this pack's files to their repository.">
              <select aria-label="Commit to repository" value={form.commit} onChange={(e) => set("commit", e.target.value as Commit)} className={inputCls}>
                <option value="">{cur ? `Keep (${cur.commitToRepo})` : "Default (forbidden)"}</option>
                <option value="allowed">allowed</option>
                <option value="forbidden">forbidden</option>
              </select>
            </Field>
          </div>
          <p className="mt-3 text-[11.5px] text-fg-subtle">Saving writes pack.yaml in the catalog and updates the index. Assetarium does not run git: commit the change in the catalog repository yourself.</p>
        </div>
      )}
      {result && <ResultView r={result} />}
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}

function LicenseLine({ l }: { l: LicenseInfo }) {
  return (
    <div className="mt-0.5 text-fg">
      <span className="font-mono">{clipText(l.id, 80)}</span>
      {l.file && (
        <span className="text-fg-muted">
          {" "}
          · file <span className="font-mono">{clipText(l.file, 120)}</span>
        </span>
      )}
      <span className="text-fg-subtle"> · committing files to game repositories {l.commitToRepo}</span>
    </div>
  );
}

/** The backend's warnings, without the staged-update one when the alert above already says it. */
export function resultWarnings(r: SetLicenseResult): string[] {
  return r.stagedUpdates.length ? r.warnings.filter((w) => !/\bstag(ed|e again)\b/i.test(w)) : r.warnings;
}

function ResultView({ r }: { r: SetLicenseResult }) {
  const warnings = resultWarnings(r);
  return (
    <div data-testid="license-result" data-changed={r.changed || undefined}>
      <div className="rounded-[8px] border border-line bg-surface-2 px-3 py-2 text-[12.5px]">
        <div className="font-medium text-fg">{r.changed ? (r.after ? "License saved." : "License cleared.") : "Nothing changed: the license was already recorded like this."}</div>
        <div className="mt-1 grid grid-cols-[64px_1fr] gap-x-2 gap-y-0.5 text-[12px]">
          <span className="text-fg-subtle">Before</span>
          {r.before ? <LicenseLine l={r.before} /> : <span className="text-fg-muted">not recorded</span>}
          <span className="text-fg-subtle">After</span>
          {r.after ? <LicenseLine l={r.after} /> : <span className="text-fg-muted">not recorded</span>}
        </div>
      </div>
      {r.stagedUpdates.length > 0 && (
        <div role="alert" data-testid="license-staged" className="mt-3 flex items-start gap-2 rounded-[8px] bg-[color-mix(in_srgb,var(--warning)_14%,transparent)] px-3 py-2 text-[12.5px] text-fg">
          <TriangleAlert size={14} className="mt-px shrink-0 text-warning" />
          <div className="min-w-0 flex-1">
            The staged {r.stagedUpdates.length === 1 ? "update" : "updates"} {r.stagedUpdates.map((v) => clipText(v, 32)).join(", ")} of {r.pack} {r.stagedUpdates.length === 1 ? "was" : "were"} built with the old pack.yaml: stage again before applying.
          </div>
          <button type="button" onClick={() => useDialogs.getState().openUpdate(r.pack)} className={`${btnOutline} h-7`} data-testid="license-stage-again">
            <RefreshCcwDot size={13} /> Stage again…
          </button>
        </div>
      )}
      {warnings.length > 0 && (
        <ul className="mt-2 space-y-1" data-testid="license-warnings">
          {warnings.map((w, i) => (
            <li key={i} className="flex items-start gap-2 rounded-[7px] bg-surface-2 px-2.5 py-1.5 text-[12px] text-fg">
              <TriangleAlert size={13} className="mt-px shrink-0 text-warning" /> <span className="min-w-0 break-words">{clipText(w, 400)}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
