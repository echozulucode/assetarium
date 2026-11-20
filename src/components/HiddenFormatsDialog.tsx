// Settings → Hidden formats… (WP-72U, contract v5 §19.25.6): the machine-local list of formats whose
// assets search leaves out. Edits a draft; Save sends it through `setHiddenFormats` and takes the
// normalized list back.
import { EyeOff, Plus } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { FormatDto } from "../api/types";
import { backend } from "../app/backendRef";
import { clipText, formatCount } from "../lib/format";
import { useApp } from "../stores/appStore";
import { DEFAULT_HIDDEN_FORMATS, formatListText, MAX_HIDDEN_FORMATS, normalizeFormats, parseFormatList, sortFormats, useHiddenFormats } from "../stores/hiddenFormats";
import { btnGhost, btnOutline, btnPrimary, inputCls, Modal } from "./Modal";

const NO_FORMATS: string[] = [];

/** `TaxonomyResponse.formats` when the backend lists them (§19.25.6), else null. */
function formatsOf(t: Record<string, unknown>): FormatDto[] | null {
  const f = t.formats;
  if (!Array.isArray(f)) return null;
  return f.filter((x): x is FormatDto => !!x && typeof x === "object" && typeof (x as FormatDto).name === "string").map((x) => ({ name: x.name, count: typeof x.count === "number" ? x.count : 0, hidden: x.hidden === true }));
}

export function HiddenFormatsDialog() {
  const open = useHiddenFormats((s) => s.open);
  if (!open) return null;
  return <Dialog />;
}

function Dialog() {
  const current = useApp((s) => s.state?.hiddenFormats ?? NO_FORMATS);
  const saving = useHiddenFormats((s) => s.saving);
  const error = useHiddenFormats((s) => s.error);
  const close = useHiddenFormats((s) => s.close);
  const [draft, setDraft] = useState<string[]>(() => normalizeFormats(current).formats);
  const [known, setKnown] = useState<FormatDto[] | null>(null);
  const [text, setText] = useState("");
  const [typed, setTyped] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    backend()
      .listTaxonomy()
      .then((t) => alive && setKnown(formatsOf(t) ?? []))
      .catch(() => alive && setKnown([]));
    return () => {
      alive = false;
    };
  }, []);

  // Every format of the catalog, plus hidden ones it does not have; alphabetical.
  const rows = useMemo(() => {
    const byName = new Map<string, number | null>((known ?? []).map((f) => [f.name.toLowerCase(), f.count]));
    for (const f of draft) if (!byName.has(f)) byName.set(f, null);
    for (const f of current) if (!byName.has(f)) byName.set(f, null);
    return sortFormats([...byName], ([n]) => n);
  }, [known, draft, current]);

  const set = new Set(draft);
  const toggle = (f: string) => setDraft(set.has(f) ? draft.filter((x) => x !== f) : normalizeFormats([...draft, f]).formats);
  const add = () => {
    const parts = parseFormatList(text);
    if (!parts.length) return;
    const { formats, invalid } = normalizeFormats([...draft, ...parts]);
    if (invalid.length) {
      setTyped(`Not a format ID: ${invalid.map((s) => clipText(s, 24)).join(", ")}. Use letters, digits, - or _ (at most 16).`);
      return;
    }
    if (new Set([...draft, ...parts]).size > MAX_HIDDEN_FORMATS) {
      setTyped(`At most ${MAX_HIDDEN_FORMATS} formats can be hidden.`);
      return;
    }
    setTyped(null);
    setDraft(formats);
    setText("");
  };
  const changed = formatListText(draft) !== formatListText(normalizeFormats(current).formats);

  return (
    <Modal
      label="Hidden formats"
      testId="hidden-formats-dialog"
      icon={<EyeOff size={15} className="text-fg-muted" />}
      title="Hidden formats"
      onClose={close}
      width={460}
      footer={
        <>
          <button type="button" className={`${btnGhost} mr-auto`} onClick={() => setDraft([...DEFAULT_HIDDEN_FORMATS])} disabled={saving}>
            Reset to {formatListText(DEFAULT_HIDDEN_FORMATS)}
          </button>
          <button type="button" className={btnGhost} onClick={close}>
            Cancel
          </button>
          <button type="button" className={btnPrimary} disabled={!changed || saving} onClick={() => void useHiddenFormats.getState().save(draft)}>
            {saving ? "Saving…" : "Save"}
          </button>
        </>
      }
    >
      <p className="text-[12.5px] leading-relaxed text-fg-muted">
        Search leaves out assets whose files are <em>all</em> in a hidden format. Choosing the format under Filters → Format still shows them. The list is kept on this machine; the MCP server reads it when it starts.
      </p>
      <div className="mt-3 overflow-hidden rounded-[8px] border border-line">
        <div className="scroll-quiet max-h-[260px] overflow-y-auto" role="group" aria-label="Formats">
          {known === null && <div className="px-3 py-2 text-[12px] text-fg-subtle">Loading formats…</div>}
          {rows.map(([name, count]) => (
            <label key={name} className="flex h-[28px] cursor-pointer items-center gap-2 px-3 text-[12.5px] hover:bg-surface-2" data-format={name}>
              <input type="checkbox" checked={set.has(name)} onChange={() => toggle(name)} aria-label={`Hide ${name}`} className="accent-[var(--accent)]" />
              <span className={`min-w-0 flex-1 truncate font-mono ${set.has(name) ? "text-fg" : "text-fg-muted"}`}>{clipText(name, 24)}</span>
              {set.has(name) && <EyeOff size={12} className="shrink-0 text-fg-subtle" aria-label="hidden" />}
              <span className="w-14 shrink-0 text-right text-[11.5px] text-fg-subtle tnum">{count === null ? "—" : formatCount(count)}</span>
            </label>
          ))}
        </div>
      </div>
      <div className="mt-3 flex items-center gap-2">
        <input
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            setTyped(null);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              add();
            }
          }}
          placeholder="Another format, e.g. txt"
          aria-label="Format to hide"
          className={inputCls}
        />
        <button type="button" className={btnOutline} onClick={add} disabled={!text.trim()}>
          <Plus size={13} /> Hide
        </button>
      </div>
      {typed && <div className="mt-1.5 text-[12px] text-danger" role="alert">{typed}</div>}
      <div className="mt-3 text-[12px] text-fg-muted" data-testid="hidden-summary">
        {draft.length ? (
          <>
            Hidden: <span className="font-mono text-fg">{formatListText(draft)}</span>
          </>
        ) : (
          "No format is hidden."
        )}
      </div>
      {error && <div className="mt-2 text-[12px] text-danger" role="alert">Couldn't save: {error}</div>}
    </Modal>
  );
}
