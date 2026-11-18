// Tag editor (WP-64, contract §19.5.6): the effective tags and category with their source and
// provisional marks; add/remove tags, pick a category from the taxonomy, mark reviewed -> `tag_assets`.
import { Check, Pencil, Plus, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { AssetId, TagDto } from "../api/types";
import { errorMessage, normalizeError } from "../api/errors";
import { backend } from "../app/backendRef";
import { NO_EDITS, addTag, categoriesFor, categoryProvisional, hasEdits, kindParents, removeTag, sourceLabel, tagRows, toRequest, type TagEdits, type TagRow } from "../app/tagEdits";
import { useTaxonomy } from "../app/taxonomy";
import { clipText } from "../lib/format";
import { useDetail } from "../stores/detailStore";
import { useSearch } from "../stores/searchStore";
import { toast, useUi } from "../stores/uiStore";

const SOURCE_TITLE: Record<TagDto["source"], string> = {
  fact: "Read from the file",
  publisher: "From the publisher's data",
  rules: "Rule pack",
  llm: "Suggested by the classifier",
  override: "Set by you",
  folder: "From the folder name",
};

function chipTitle(r: TagRow): string {
  const src = r.sources.map((s) => SOURCE_TITLE[s]).join(", ");
  const conf = r.confidence !== undefined ? ` · ${Math.round(r.confidence * 100)}%` : "";
  return `${src}${conf}${r.provisional ? " · provisional (not reviewed)" : ""}`;
}

export interface TagEditorProps {
  ids: AssetId[];
  /** Single asset: its effective tags, category and kind. Several assets: omitted. */
  tags?: TagDto[];
  category?: string | null;
  kind?: string;
}

export function TagEditor({ ids, tags = [], category, kind }: TagEditorProps) {
  const single = ids.length === 1;
  const [editing, setEditing] = useState(false);
  const [edits, setEdits] = useState<TagEdits>(NO_EDITS);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const tax = useTaxonomy(editing);
  const rows = useMemo(() => tagRows(tags), [tags]);
  const names = useMemo(() => rows.map((r) => r.tag), [rows]);
  const catProvisional = categoryProvisional(category, tags);
  const categories = useMemo(() => categoriesFor(tax, kind ?? "", kindParents(tax)), [tax, kind]);
  const key = ids.join(",");

  // A different asset (or selection) discards pending edits.
  useEffect(() => {
    setEditing(false);
    setEdits(NO_EDITS);
    setDraft("");
    setError(null);
  }, [key]);

  // The editor owns the keyboard while open (gallery shortcuts stand down).
  useEffect(() => {
    if (!editing) return;
    useUi.getState().popoverOpened();
    return () => useUi.getState().popoverClosed();
  }, [editing]);

  const cancel = () => {
    setEditing(false);
    setEdits(NO_EDITS);
    setDraft("");
    setError(null);
  };

  const save = async () => {
    let e = edits;
    if (draft.trim()) e = addTag(e, draft, names);
    const req = toRequest(ids, e);
    if (!req) return cancel();
    setBusy(true);
    setError(null);
    try {
      const r = await backend().tagAssets(req);
      const n = r.updated.length;
      toast.success(n === 1 ? "Tags saved" : `Tagged ${n} assets`, r.files.length ? r.files.join(", ") : undefined);
      if (r.notFound.length) toast.error(`${r.notFound.length} not found`, r.notFound.slice(0, 3).join(", "));
      cancel();
      useDetail.getState().invalidate();
    } catch (err) {
      const f = normalizeError(err);
      setError(f.kind === "invalid" ? `Not saved: ${f.message}` : errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const filterBy = (t: string) => {
    const s = useSearch.getState();
    s.setFilters({ ...s.filters, tags: [...new Set([...(s.filters.tags ?? []), t])] });
  };

  const shownCategory = edits.category !== undefined ? edits.category : category;

  return (
    <section className="mt-5" data-tag-editor={editing ? "editing" : "view"}>
      <div className="mb-1.5 flex items-center justify-between">
        <h3 className="text-[11.5px] font-semibold tracking-wide text-fg-subtle uppercase">{single ? "Classification" : `Tag ${ids.length} assets`}</h3>
        {!editing && (
          <button type="button" onClick={() => setEditing(true)} className="focus-ring flex h-6 items-center gap-1 rounded-[5px] px-1.5 text-[11.5px] text-fg-muted transition-colors hover:bg-surface-2 hover:text-fg">
            <Pencil size={11} /> Edit
          </button>
        )}
      </div>

      {(single || editing) && (
        <div className="mb-2 flex items-center gap-2 text-[12.5px]">
          <span className="w-[64px] shrink-0 text-fg-subtle">Category</span>
          {editing ? (
            <select
              aria-label="Category"
              value={shownCategory ?? ""}
              onChange={(e) => setEdits({ ...edits, category: e.target.value || undefined })}
              className="focus-ring h-7 min-w-0 flex-1 rounded-[6px] border border-line bg-surface-2 px-1.5 text-[12.5px] text-fg"
            >
              <option value="">{single ? (category ? `${category} (unchanged)` : "none") : "unchanged"}</option>
              {categories.map((c) => (
                <option key={c} value={c}>
                  {c}
                </option>
              ))}
            </select>
          ) : shownCategory ? (
            <span className={["flex h-[22px] items-center gap-1 rounded-full px-2 text-[11.5px]", catProvisional ? "border border-dashed border-warning text-fg-muted" : "bg-surface-2 text-fg"].join(" ")} title={catProvisional ? "Provisional: from a folder role or an un-audited classifier label" : undefined} data-provisional={catProvisional ? "1" : "0"}>
              {shownCategory}
              {catProvisional && <span className="text-[9.5px] font-semibold text-warning uppercase">provisional</span>}
            </span>
          ) : (
            <span className="text-fg-subtle">none</span>
          )}
        </div>
      )}

      {rows.length + edits.add.length > 0 && (
        <div className="flex flex-wrap gap-1.5" aria-label="Tags">
          {rows.map((r) => {
            const removed = edits.remove.includes(r.tag);
            return (
              <span
                key={r.tag}
                title={chipTitle(r)}
                data-tag={r.tag}
                data-provisional={r.provisional ? "1" : "0"}
                className={["flex h-[22px] items-center gap-1 rounded-full pr-1 pl-2 text-[11.5px]", r.provisional ? "border border-dashed border-line-strong text-fg-muted" : "bg-surface-2 text-fg", removed ? "line-through opacity-50" : ""].join(" ")}
              >
                <button type="button" disabled={editing} onClick={() => filterBy(r.tag)} className="focus-ring max-w-[260px] truncate rounded-[4px] disabled:cursor-default">
                  {clipText(r.tag, 128)}
                </button>
                <span className={`pr-1 text-[9.5px] uppercase ${r.provisional ? "text-warning" : "text-fg-subtle"}`}>
                  {r.provisional ? `${sourceLabel(r)}?` : sourceLabel(r) === "you" ? "you" : ""}
                </span>
                {editing && (
                  <button type="button" aria-label={removed ? `Keep ${r.tag}` : `Remove ${r.tag}`} onClick={() => setEdits(removed ? addTag(edits, r.tag, names) : removeTag(edits, r.tag))} className="focus-ring -ml-0.5 flex h-4 w-4 items-center justify-center rounded-full text-fg-subtle hover:bg-tile-hover hover:text-fg">
                    {removed ? <Plus size={10} /> : <X size={10} />}
                  </button>
                )}
              </span>
            );
          })}
          {edits.add.map((t) => (
            <span key={`+${t}`} data-tag={t} data-pending="add" className="flex h-[22px] items-center gap-1 rounded-full bg-accent-soft pr-1 pl-2 text-[11.5px] text-accent">
              {t}
              <button type="button" aria-label={`Undo ${t}`} onClick={() => setEdits(removeTag(edits, t))} className="focus-ring flex h-4 w-4 items-center justify-center rounded-full hover:bg-tile-hover">
                <X size={10} />
              </button>
            </span>
          ))}
        </div>
      )}
      {!editing && rows.length === 0 && single && <div className="text-[12px] text-fg-subtle">No tags yet.</div>}

      {editing && (
        <div className="mt-2 space-y-2">
          <form
            className="flex items-center gap-1.5"
            onSubmit={(e) => {
              e.preventDefault();
              setEdits(addTag(edits, draft, names));
              setDraft("");
            }}
          >
            <input
              autoFocus
              aria-label="Add tag"
              placeholder={ids.length > 1 ? "Add a tag to all" : "Add a tag"}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  cancel();
                }
              }}
              className="focus-ring h-7 min-w-0 flex-1 rounded-[6px] border border-line bg-surface-2 px-2 text-[12.5px] text-fg placeholder:text-fg-subtle"
            />
            <button type="submit" aria-label="Add" disabled={!draft.trim()} className="focus-ring flex h-7 w-7 items-center justify-center rounded-[6px] border border-line text-fg-muted hover:bg-surface-2 disabled:opacity-40">
              <Plus size={13} />
            </button>
          </form>
          <label className="flex items-center gap-2 text-[12px] text-fg-muted">
            <input type="checkbox" checked={edits.reviewed} onChange={(e) => setEdits({ ...edits, reviewed: e.target.checked })} className="accent-[var(--accent)]" />
            Mark as reviewed
          </label>
          {error && (
            <div role="alert" className="rounded-[6px] bg-danger-soft px-2 py-1.5 text-[12px] text-danger">
              {error}
            </div>
          )}
          <div className="flex items-center justify-end gap-1.5">
            <button type="button" onClick={cancel} className="focus-ring h-7 rounded-[6px] px-2.5 text-[12.5px] text-fg-muted hover:bg-surface-2 hover:text-fg">
              Cancel
            </button>
            <button type="button" disabled={busy || (!hasEdits(edits) && !draft.trim())} onClick={() => void save()} className="focus-ring flex h-7 items-center gap-1 rounded-[6px] bg-accent px-2.5 text-[12.5px] font-medium text-accent-fg hover:bg-accent-hover disabled:opacity-45">
              <Check size={12} /> {busy ? "Saving" : "Save"}
            </button>
          </div>
          <p className="text-[11px] leading-relaxed text-fg-subtle">Saved to the catalog's tags.yaml; wins over rules and classifier labels.</p>
        </div>
      )}
    </section>
  );
}
