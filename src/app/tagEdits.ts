// Tag editor logic (WP-64): pending edits -> `tag_assets` request, provisional marks, the
// categories the taxonomy offers for an asset. Pure functions; the component is TagEditor.tsx.
import type { AssetId, TagDto, TagRequest, TaxonomyResponse } from "../api/types";

export interface TagEdits {
  add: string[];
  remove: string[];
  /** `undefined` = unchanged. */
  category?: string;
  reviewed: boolean;
}

export const NO_EDITS: TagEdits = { add: [], remove: [], reviewed: false };

/** A tag as typed: trimmed, lower case, inner spaces to `-`, at most 64 characters. */
export function normalizeTag(raw: string): string {
  return raw.trim().toLowerCase().replace(/\s+/g, "-").slice(0, 64);
}

/** Add a tag: undoes a pending removal, ignores one the asset already has (effective, not removed). */
export function addTag(e: TagEdits, raw: string, current: readonly string[]): TagEdits {
  const t = normalizeTag(raw);
  if (!t) return e;
  if (e.remove.includes(t)) return { ...e, remove: e.remove.filter((x) => x !== t) };
  if (current.includes(t) || e.add.includes(t)) return e;
  return { ...e, add: [...e.add, t] };
}

/** Remove a tag: undoes a pending add, else records a removal of an effective tag. */
export function removeTag(e: TagEdits, t: string): TagEdits {
  if (e.add.includes(t)) return { ...e, add: e.add.filter((x) => x !== t) };
  if (e.remove.includes(t)) return e;
  return { ...e, remove: [...e.remove, t] };
}

export function hasEdits(e: TagEdits): boolean {
  return e.add.length > 0 || e.remove.length > 0 || e.category !== undefined || e.reviewed;
}

/** The `tag_assets` request for `ids`, or null when nothing changes. */
export function toRequest(ids: AssetId[], e: TagEdits): TagRequest | null {
  if (ids.length === 0 || !hasEdits(e)) return null;
  const req: TagRequest = { ids };
  if (e.add.length) req.add = [...e.add];
  if (e.remove.length) req.remove = [...e.remove];
  if (e.category !== undefined) req.category = e.category;
  if (e.reviewed) req.reviewed = true;
  return req;
}

/** One row per tag name: the strongest source wins the display (override > fact > publisher >
 *  accepted llm/rules > provisional). Provisional only when every source is provisional. */
export interface TagRow {
  tag: string;
  sources: TagDto["source"][];
  provisional: boolean;
  confidence?: number;
  override: boolean;
}

export function tagRows(tags: readonly TagDto[]): TagRow[] {
  const by = new Map<string, TagRow>();
  for (const t of tags) {
    const r = by.get(t.tag) ?? { tag: t.tag, sources: [], provisional: true, override: false };
    if (!r.sources.includes(t.source)) r.sources.push(t.source);
    r.provisional = r.provisional && t.provisional;
    if (t.source === "override") r.override = true;
    if (t.confidence !== undefined) r.confidence = Math.max(r.confidence ?? 0, t.confidence);
    by.set(t.tag, r);
  }
  return [...by.values()].sort((a, b) => (a.tag < b.tag ? -1 : a.tag > b.tag ? 1 : 0));
}

/** Short label of where a tag came from, for the chip ("rules", "LLM", "you", …). */
export function sourceLabel(r: TagRow): string {
  if (r.override) return "you";
  if (r.sources.includes("llm") && !r.sources.includes("rules")) return "LLM";
  if (r.sources.includes("rules")) return "rules";
  return r.sources[0] ?? "";
}

/**
 * Whether the effective category is provisional. Contract §19.14: the flag is carried on tag rows
 * only (no DDL change in v5), each rules/LLM tag row carrying its label's confidence and flag. This
 * mirrors `classify::effective`: an override wins (not provisional); an accepted LLM label (its rows
 * are not provisional) wins next; otherwise the rules and un-accepted LLM labels compete on
 * confidence, rules on a tie, and the winner's flag is the category's. A label without tags (a
 * kind-only or folder-role rule) is invisible here.
 */
export function categoryProvisional(category: string | undefined | null, tags: readonly TagDto[]): boolean {
  if (!category) return false;
  if (tags.some((t) => t.source === "override")) return false;
  const label = (src: "rules" | "llm") => {
    const rows = tags.filter((t) => t.source === src);
    if (!rows.length) return null;
    return { conf: Math.max(...rows.map((t) => t.confidence ?? 0)), provisional: rows.every((t) => t.provisional) };
  };
  const rules = label("rules");
  const llm = label("llm");
  if (llm && !llm.provisional) return false; // accepted LLM wins
  if (rules && llm) return llm.conf > rules.conf ? true : rules.provisional;
  if (llm) return true;
  return rules ? rules.provisional : false;
}

interface CategoryEntry {
  name: string;
  kinds: string[];
}

/** Category names the taxonomy allows for `kind` (a category with no kinds fits any kind). */
export function categoriesFor(tax: TaxonomyResponse | null, kind: string, parents: Record<string, string | null> = {}): string[] {
  // The real taxonomy lists `{name, kinds}`; a plain name list (the mock's) fits any kind.
  const cats = ((tax?.categories as (CategoryEntry | string)[] | undefined) ?? []).map((c) => (typeof c === "string" ? { name: c, kinds: [] } : c));
  const chain = new Set<string>();
  for (let k: string | null | undefined = kind; k && !chain.has(k); k = parents[k]) chain.add(k);
  const fits = cats.filter((c) => c.name && (!c.kinds?.length || c.kinds.some((k) => chain.has(k)))).map((c) => c.name);
  return [...new Set(fits)].sort();
}

/** `kind -> parent` from the taxonomy's kinds list. */
export function kindParents(tax: TaxonomyResponse | null): Record<string, string | null> {
  const out: Record<string, string | null> = {};
  for (const k of (tax?.kinds as { name: string; parent?: string | null }[] | undefined) ?? []) out[k.name] = k.parent ?? null;
  return out;
}
