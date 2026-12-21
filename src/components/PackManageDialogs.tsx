// Pack management dialogs (contract v5 §19.27.1, §19.27.2; features/catalog/pack_management.feature):
// Remove pack (a report first, then a confirmation; nothing is deleted), Edit details (title,
// publisher, homepage, own pack), and the licence dialog opened from a pack menu.
import { LoaderCircle, PackageMinus, Pencil } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { PackInfo, RemovePackReport } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText, formatCount } from "../lib/format";
import { releaseLabel } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { Alert, Field } from "./AddPackDialog";
import { btnGhost, btnPrimary, inputCls, Modal } from "./Modal";
import { PackLicenseDialog } from "./PackLicenseDialog";

export function PackManageDialogs() {
  const remove = useDialogs((s) => s.removePack);
  const edit = useDialogs((s) => s.editPack);
  const license = useDialogs((s) => s.licensePack);
  return (
    <>
      {remove && <RemoveDialog pack={remove} />}
      {edit && <EditDialog pack={edit} />}
      {license && <PackLicenseDialog pack={license.pack} title={license.title} onClose={() => useDialogs.getState().closeLicense()} />}
    </>
  );
}

function RemoveDialog({ pack }: { pack: string }) {
  const close = useDialogs((s) => s.closeRemovePack);
  const [report, setReport] = useState<RemovePackReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    backend()
      .removePack({ pack, dryRun: true })
      .then((r) => live && setReport(r))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [pack]);

  const needsTyping = (report?.projects.length ?? 0) > 0;
  const ok = report && (!needsTyping || typed.trim() === pack);
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await backend().removePack({ pack, confirmProjects: needsTyping });
      toast.success(`${r.title} removed`, "Hidden from search and the app; no file was deleted. Restore it from Packs.");
      void useApp.getState().refresh();
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      label="Remove pack"
      testId="remove-pack-dialog"
      icon={<PackageMinus size={15} className="shrink-0 text-danger" />}
      title={report ? `Remove ${clipText(report.title, 80)}?` : "Remove pack"}
      onClose={close}
      width={540}
      footer={
        <>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={!ok || busy} onClick={() => void run()} className={btnPrimary} data-testid="confirm-remove">
            {busy ? <LoaderCircle size={13} className="spin" /> : <PackageMinus size={13} />} Remove pack
          </button>
        </>
      }
    >
      {!report && !error && <div className="skeleton h-20 rounded-[8px] bg-tile" />}
      {report && (
        <div className="space-y-3 text-[12.5px] text-fg-muted">
          <p className="text-fg">
            No files are deleted. The pack&rsquo;s folder and its catalog files stay where they are; the pack is hidden from search, filters and the folder tree, and this machine forgets its folder.
          </p>
          <div className="rounded-[8px] border border-line bg-surface-2 px-3 py-2">
            <div className="font-medium text-fg">{clipText(report.title, 120)}</div>
            <div className="font-mono text-[11.5px] text-fg-subtle">
              {report.pack} · {releaseLabel(report.release)} · {formatCount(report.assets)} assets
            </div>
            {report.root && (
              <div className="mt-1 truncate font-mono text-[11px] text-fg-subtle" title={report.root}>
                {report.root}
              </div>
            )}
          </div>
          {report.projects.length > 0 && (
            <div data-testid="remove-projects">
              <div className="font-medium text-warning">Registered projects use its assets:</div>
              <ul className="mt-1 list-disc pl-5">
                {report.projects.map((p) => (
                  <li key={p.path}>
                    <span className="font-mono">{clipText(p.path, 120)}</span> — {formatCount(p.assets)} locked
                  </li>
                ))}
              </ul>
              <div className="mt-1">Their check will report these assets as belonging to a removed pack until you restore it.</div>
            </div>
          )}
          {report.references.length > 0 && (
            <div>
              Kits or tags in other packs name its assets:{" "}
              {report.references.map((r) => `${r.pack}/${r.file} (${r.ids})`).join(", ")}
            </div>
          )}
          {report.staged.length > 0 && <div>Staged update {report.staged.join(", ")} is kept but cannot be applied while the pack is removed.</div>}
          <div>You can restore it later from Packs → Removed packs, with the same asset IDs.</div>
          {needsTyping && (
            <Field label={`Type ${report.pack} to confirm`}>
              <input aria-label="Pack ID to confirm" value={typed} onChange={(e) => setTyped(e.target.value)} spellCheck={false} className={`${inputCls} font-mono`} />
            </Field>
          )}
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}

function EditDialog({ pack }: { pack: string }) {
  const close = useDialogs((s) => s.closeEditPack);
  const [info, setInfo] = useState<PackInfo | null>(null);
  const publisherOf = useApp((s) => s.state?.catalog?.packs.find((p) => p.pack === pack)?.publisher ?? "");
  const [form, setForm] = useState({ title: "", publisher: "", own: false });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    backend()
      .listPacks()
      .then((ps) => {
        if (!live) return;
        const p = ps.find((x) => x.pack === pack) ?? null;
        setInfo(p);
        if (p) setForm({ title: p.title, publisher: publisherOf, own: p.own ?? false });
      })
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [pack, publisherOf]);

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await backend().editPack({ pack, title: form.title, publisher: form.publisher, own: form.own });
      if (r.changed) toast.success(`${pack} updated`, r.warnings.find((w) => w.includes("regroup")));
      void useApp.getState().refresh();
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      label="Edit pack"
      testId="edit-pack-dialog"
      icon={<Pencil size={15} className="shrink-0 text-fg-muted" />}
      title={`Edit ${pack}`}
      onClose={close}
      width={480}
      footer={
        <>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={!info || busy || !form.title.trim()} onClick={() => void save()} className={btnPrimary}>
            {busy ? <LoaderCircle size={13} className="spin" /> : null} Save
          </button>
        </>
      }
    >
      {!info && !error && <div className="skeleton h-20 rounded-[8px] bg-tile" />}
      {info && (
        <div className="space-y-3">
          <Field label="Title">
            <input aria-label="Title" value={form.title} onChange={(e) => setForm({ ...form, title: e.target.value })} className={inputCls} />
          </Field>
          <Field label="Publisher" hint="Leave empty to clear it.">
            <input aria-label="Publisher" value={form.publisher} onChange={(e) => setForm({ ...form, publisher: e.target.value })} className={inputCls} />
          </Field>
          <label className="flex items-start gap-2 text-[12.5px] text-fg">
            <input type="checkbox" checked={form.own} onChange={(e) => setForm({ ...form, own: e.target.checked })} className="mt-0.5" aria-label="I made this pack" />
            <span>
              I made this pack
              <span className="block text-[11.5px] text-fg-subtle">Your own packs need no licence and are never flagged for one.</span>
            </span>
          </label>
          <div className="text-[11.5px] text-fg-subtle">
            Asset IDs and handles do not change. The catalog will have an uncommitted change in <span className="font-mono">packs/{pack}/pack.yaml</span>.
          </div>
        </div>
      )}
      {error && <Alert tone="danger">{error}</Alert>}
    </Modal>
  );
}
