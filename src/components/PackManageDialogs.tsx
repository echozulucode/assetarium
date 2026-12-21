// Pack management dialogs (contract v5 §19.27.1, §19.27.2; features/catalog/pack_management.feature):
// Remove pack (a short confirmation; nothing is deleted), Edit details (title,
// publisher, homepage, own pack), and the licence dialog opened from a pack menu.
import { LoaderCircle, PackageMinus, Pencil } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "../api/errors";
import type { PackInfo } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { clipText } from "../lib/format";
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
  const info = useApp((s) => s.state?.catalog?.packs.find((p) => p.pack === pack));
  const title = info?.title || pack;
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await backend().removePack({ pack });
      toast.success(`${clipText(r.title, 80)} removed`);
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
      icon={<PackageMinus size={15} className="shrink-0 text-fg-muted" />}
      title={`Remove ${clipText(title, 80)}?`}
      onClose={close}
      width={420}
      footer={
        <>
          <button type="button" onClick={close} className={btnGhost}>
            Cancel
          </button>
          <button type="button" disabled={busy} onClick={() => void run()} className={btnPrimary} data-testid="confirm-remove">
            {busy ? <LoaderCircle size={13} className="spin" /> : <PackageMinus size={13} />} Remove
          </button>
        </>
      }
    >
      <p className="text-[12px] text-fg-subtle" data-testid="remove-note">
        Its files stay on disk. Add the folder again to bring it back.
      </p>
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
