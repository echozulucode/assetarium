// Add pack > an older release from a hash listing (WP-69, plan decision 19): a listing file (OKF
// `path-index.ndjson`, an Assetarium manifest, or a hashlist), a "references from" folder holding
// the same bytes (for KayKit v5: the v6.1 folder), a preflight of the listing (line count, format
// errors with line numbers, what still needs references), then `pack add --from-manifest` as the
// `pack` job. No folder is recorded for the pack; Update pack with the newer folder follows.
// WP-71U: a listing has names only, so the backend lists license files by name and never suggests
// a license (§19.24.3); the form shows them and fills in only what the backend suggests.
import { FileSearch, FileText, FolderOpen, LoaderCircle, PackagePlus } from "lucide-react";
import { useCallback, useMemo, useRef, useState } from "react";
import { errorMessage } from "../api/errors";
import type { ListingFormat, ListingPreflight } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { formatCount } from "../lib/format";
import { formatBytes, ignoreProblem, licenseProblem, packIdProblem, splitIgnore, versionProblem, withIgnore } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { Alert, Field, RULE_LABEL } from "./AddPackDialog";
import { btnGhost, btnOutline, btnPrimary, inputCls, labelCls, Modal } from "./Modal";
import { DetectedNote, LicenseFiles, licensePrefill } from "./PackLicenseDialog";

const FORMATS: { id: ListingFormat; label: string }[] = [
  { id: "okf", label: "OKF path index (path-index.ndjson)" },
  { id: "assetarium", label: "Assetarium manifest (*.manifest.ndjson)" },
  { id: "hashlist", label: "Hash list (path, size, blake3 / sha256)" },
];

interface Form {
  pack: string;
  version: string;
  title: string;
  license: string;
  rules: string;
  ignore: string;
  sha256: boolean;
  allowMissing: boolean;
}

const EMPTY: Form = { pack: "", version: "", title: "", license: "", rules: "default", ignore: "", sha256: true, allowMissing: false };

export function ListingDialog({ onFolder }: { onFolder: () => void }) {
  const close = useDialogs((s) => s.closeAddPack);
  const packs = useApp((s) => s.state?.catalog?.packs);
  const taken = useMemo(() => packs?.map((p) => p.pack) ?? [], [packs]);
  const desktop = backend().kind === "tauri";
  const [file, setFile] = useState("");
  const [format, setFormat] = useState<ListingFormat>("okf");
  const [refs, setRefs] = useState("");
  const [pf, setPf] = useState<ListingPreflight | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [form, setForm] = useState<Form>(EMPTY);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const n = useRef(0);
  // The last suggestions: a field still holding one follows a newer check (until the user edits it).
  const sug = useRef({ pack: "", title: "", version: "", rules: "default", license: "" });
  const set = <K extends keyof Form>(k: K, v: Form[K]) => setForm((f) => ({ ...f, [k]: v }));

  const check = useCallback(
    async (opts: { ignore?: string; keepForm?: boolean } = {}) => {
      if (!file.trim()) return;
      const mine = ++n.current;
      setChecking(true);
      setCheckError(null);
      setError(null);
      try {
        const ignoreText = opts.ignore ?? form.ignore;
        const r = await backend().preflightListing({ file: file.trim(), format, refsFrom: refs.trim() || null, ignore: splitIgnore(ignoreText) });
        if (mine !== n.current) return;
        setPf(r);
        const prev = sug.current;
        const next = { pack: r.suggestedPack, title: r.suggestedTitle, version: r.suggestedVersion ?? "", rules: r.suggestedRules, license: licensePrefill(r.license)?.id ?? "" };
        sug.current = next;
        const follow = (cur: string, old: string, neu: string) => (!cur || cur === old ? neu : cur);
        if (!opts.keepForm) setForm((f) => ({ ...f, ignore: ignoreText, pack: follow(f.pack, prev.pack, next.pack), title: follow(f.title, prev.title, next.title), version: follow(f.version, prev.version, next.version), license: f.license === prev.license ? next.license : f.license, rules: f.rules === prev.rules || f.rules === "default" ? next.rules : f.rules }));
      } catch (e) {
        if (mine === n.current) setCheckError(errorMessage(e));
      } finally {
        if (mine === n.current) setChecking(false);
      }
    },
    [file, format, refs, form.ignore],
  );

  const browseFile = async () => {
    try {
      const p = await backend().pickFile("Choose the listing file");
      if (p) {
        setFile(p);
        setPf(null);
      }
    } catch (e) {
      setCheckError(errorMessage(e));
    }
  };
  const browseRefs = async () => {
    try {
      const p = await backend().pickFolder("Choose a folder that holds the same files (a later release)");
      if (p) {
        setRefs(p);
        setPf(null);
      }
    } catch (e) {
      setCheckError(errorMessage(e));
    }
  };
  const addIgnore = (g: string) => {
    const text = withIgnore(form.ignore, g);
    set("ignore", text);
    void check({ ignore: text, keepForm: true });
  };

  const problems = useMemo(() => ({ pack: packIdProblem(form.pack, taken), version: versionProblem(form.version), license: licenseProblem(form.license), ignore: ignoreProblem(form.ignore) }), [form, taken]);
  const valid = !problems.pack && !problems.version && !problems.license && !problems.ignore;
  // Blocking notes stop the add, except missing references when the user allows them.
  const blockingNotes = pf?.notes.filter((x) => x.blocking && !(x.code === "refs_needed" && form.allowMissing)) ?? [];
  const canAdd = !!pf && !pf.error && blockingNotes.length === 0 && valid && !busy && !checking;

  const submit = async () => {
    if (!pf || !canAdd) return;
    setBusy(true);
    setError(null);
    try {
      await backend().addPackListing({
        listing: pf.file,
        format,
        refsFrom: refs.trim() || null,
        allowMissingRefs: form.allowMissing,
        pack: form.pack.trim(),
        version: form.version.trim(),
        title: form.title.trim() || null,
        license: form.license.trim() || null,
        rules: form.rules,
        sha256: form.sha256,
        ignore: splitIgnore(form.ignore),
      });
      toast.info(`Adding ${form.pack.trim()} ${form.version.trim()} from the listing`, refs.trim() ? "Reading references first; progress shows in the status bar." : "Progress shows in the status bar.");
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      label="Add an older release from a hash listing"
      testId="add-listing-dialog"
      icon={<FileText size={15} className="shrink-0 text-fg-muted" />}
      title="Add an older release from a hash listing"
      onClose={close}
      width={660}
      footer={
        <>
          <button type="button" onClick={onFolder} className={`${btnGhost} mr-auto`}>
            Add from a folder instead
          </button>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={!canAdd} onClick={() => void submit()} className={btnPrimary} data-testid="add-listing-submit">
            {busy ? <LoaderCircle size={13} className="spin" /> : <PackagePlus size={13} />} Add release
          </button>
        </>
      }
    >
      <p className="mb-3 text-[12.5px] text-fg-muted">
        For a release whose files are gone but whose file list with hashes still exists (for KayKit v5: <span className="font-mono">sources/path-index.ndjson</span> from okf-kaykit-assets at commit 5e984888, extracted to a file). The pack gets the release and its asset IDs; no folder is recorded. Then use Update pack with the newer folder.
      </p>
      <div className="grid grid-cols-[1fr_auto] gap-x-2 gap-y-1">
        <label className={labelCls} htmlFor="listing-file">
          Listing file
        </label>
        <span />
        <input id="listing-file" value={file} onChange={(e) => (setFile(e.target.value), setPf(null))} placeholder="C:\resources\okf-v5\path-index.ndjson" spellCheck={false} className={`${inputCls} font-mono`} />
        {desktop ? (
          <button type="button" onClick={() => void browseFile()} className={btnOutline}>
            <FolderOpen size={13} /> Browse…
          </button>
        ) : (
          <span />
        )}
        <label className={`${labelCls} mt-2`} htmlFor="listing-format">
          Format
        </label>
        <span />
        <select id="listing-format" value={format} onChange={(e) => (setFormat(e.target.value as ListingFormat), setPf(null))} className={inputCls}>
          {FORMATS.map((f) => (
            <option key={f.id} value={f.id}>
              {f.label}
            </option>
          ))}
        </select>
        <span />
        <label className={`${labelCls} mt-2`} htmlFor="listing-refs">
          References from (a folder holding the same files)
        </label>
        <span />
        <input id="listing-refs" value={refs} onChange={(e) => (setRefs(e.target.value), setPf(null))} placeholder="C:\resources\game-assets\KayKit v6.1" spellCheck={false} className={`${inputCls} font-mono`} />
        {desktop ? (
          <button type="button" onClick={() => void browseRefs()} className={btnOutline}>
            <FolderOpen size={13} /> Browse…
          </button>
        ) : (
          <span />
        )}
      </div>
      <div className="mt-2 flex justify-end">
        <button type="button" disabled={!file.trim() || checking} onClick={() => void check()} className={btnOutline} data-testid="listing-check">
          {checking ? <LoaderCircle size={13} className="spin" /> : <FileSearch size={13} />} Check listing
        </button>
      </div>
      {checkError && <Alert tone="danger">{checkError}</Alert>}
      {checking && <div className="skeleton mt-3 h-16 rounded-[8px] bg-tile" />}
      {pf && !checking && (
        <div data-testid="listing-preflight" data-blocked={pf.blocked || undefined}>
          <div className="mt-3 rounded-[8px] border border-line bg-surface-2 px-3 py-2 text-[12.5px]">
            <div className="truncate font-mono text-[11.5px] text-fg-subtle" title={pf.file}>
              {pf.file}
            </div>
            <div className="mt-0.5 text-fg tnum">
              {formatCount(pf.lines)} lines · {formatBytes(pf.bytes)}
              {!pf.error && (
                <span className="text-fg-muted">
                  {" "}
                  · {formatCount(pf.listed)} listed, {formatCount(pf.kept)} kept{pf.ignored ? `, ${formatCount(pf.ignored)} ignored` : ""} · hashes {pf.hashes.join(", ") || "none"}
                </span>
              )}
            </div>
            {!pf.error && (
              <div className="mt-0.5 text-fg-muted tnum" data-testid="listing-refs">
                {formatCount(pf.refBearing)} reference-bearing files: {formatCount(pf.refsCached)} already known, {formatCount(pf.refsNeeded)} from the references folder
                {pf.refsSamePath !== null && <span> ({formatCount(pf.refsSamePath)} found at the same path{pf.refsCheckedAll ? "" : ", partly checked"})</span>}
              </div>
            )}
          </div>
          {pf.notes.length > 0 && (
            <ul className="mt-2 space-y-1.5">
              {pf.notes.map((nt, i) => {
                const waived = nt.code === "refs_needed" && form.allowMissing;
                const danger = nt.blocking && !waived;
                return (
                  <li key={i} data-note={nt.code} className={["flex items-start gap-2 rounded-[8px] px-3 py-2 text-[12.5px]", danger ? "bg-danger-soft text-danger" : "bg-[color-mix(in_srgb,var(--warning)_12%,transparent)] text-fg"].join(" ")}>
                    <div className="min-w-0 flex-1">{nt.message}</div>
                    {nt.ignore && (
                      <button type="button" onClick={() => addIgnore(nt.ignore!)} className="focus-ring shrink-0 rounded-[6px] border border-line bg-surface px-2 py-0.5 text-[11.5px] text-fg hover:bg-surface-2">
                        Ignore {nt.ignore}
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
          {!pf.error && (
            <div className="mt-4 grid grid-cols-2 gap-x-3 gap-y-3">
              <Field label="Pack ID" problem={form.pack ? problems.pack : null} hint="Permanent. For KayKit: kaykit-complete.">
                <input aria-label="Pack ID" value={form.pack} onChange={(e) => set("pack", e.target.value.toLowerCase())} spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <Field label="Version of the listed release" problem={problems.version} hint="For KayKit v5: 5.0.0.">
                <input aria-label="Version" value={form.version} onChange={(e) => set("version", e.target.value)} placeholder="5.0.0" spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              <Field label="Title">
                <input aria-label="Title" value={form.title} onChange={(e) => set("title", e.target.value)} className={inputCls} />
              </Field>
              <Field label="License (SPDX, optional)" problem={problems.license}>
                <input aria-label="License" value={form.license} onChange={(e) => set("license", e.target.value)} placeholder="CC0-1.0" spellCheck={false} className={`${inputCls} font-mono`} />
              </Field>
              {pf.license && (pf.license.candidates.length > 0 || pf.license.suggested) && (
                <div className="col-span-2 -mt-1 space-y-1.5" data-testid="listing-license">
                  <DetectedNote prefill={licensePrefill(pf.license)} id={form.license} />
                  <LicenseFiles det={pf.license} source="listing" />
                </div>
              )}
              <Field label="Rule pack">
                <select aria-label="Rule pack" value={form.rules} onChange={(e) => set("rules", e.target.value)} className={inputCls}>
                  {pf.rulePacks.map((r) => (
                    <option key={r} value={r}>
                      {RULE_LABEL[r] ?? r}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="Ignore (one pattern per line)" problem={problems.ignore} hint="Changing it? Check the listing again.">
                <textarea aria-label="Ignore patterns" value={form.ignore} onChange={(e) => set("ignore", e.target.value)} rows={2} placeholder="*.url" spellCheck={false} className={`${inputCls} h-auto resize-y py-1.5 font-mono`} />
              </Field>
              <label className="col-span-2 flex items-center gap-2 text-[12.5px] text-fg">
                <input type="checkbox" checked={form.sha256} onChange={(e) => set("sha256", e.target.checked)} className="accent-[var(--accent)]" />
                Record SHA-256 for later releases too (KayKit: on, so 6.1.0 compares by SHA-256)
              </label>
              {pf.refsNeeded > 0 && (
                <label className="col-span-2 -mt-1.5 flex items-center gap-2 text-[12.5px] text-fg">
                  <input type="checkbox" aria-label="Allow missing references" checked={form.allowMissing} onChange={(e) => set("allowMissing", e.target.checked)} className="accent-[var(--accent)]" />
                  Allow missing references (not recommended: textures become separate assets and the later update reports many changes)
                </label>
              )}
            </div>
          )}
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}
