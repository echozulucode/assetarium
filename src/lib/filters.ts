// FilterSpec <-> facet-panel helpers. Group names are the DTO's (`pack`, `kind`, `category`,
// `tag`, `format`, `rigged`, `animated`, `tileSize`, `license`, `status`) plus taxonomy facets.
import type { FilterSpec } from "../api/types";

export const GROUP_LABEL: Record<string, string> = {
  pack: "Pack",
  kind: "Kind",
  category: "Category",
  tag: "Tags",
  format: "Format",
  rigged: "Rigged",
  animated: "Animated",
  tileSize: "Tile size",
  license: "License",
  status: "Status",
};

/** Order of the fixed groups in the panel; taxonomy facets follow. */
export const GROUP_ORDER = ["pack", "kind", "category", "tag", "format", "rigged", "animated", "tileSize", "license", "status"];

export const canonGroup = (g: string) => (g === "tile_size" ? "tileSize" : g === "tags" ? "tag" : g);
export const groupLabel = (g: string) => GROUP_LABEL[g] ?? g.charAt(0).toUpperCase() + g.slice(1).replace(/_/g, " ");

const ARRAY_FIELD = { pack: "packs", kind: "kinds", category: "categories", tag: "tags", format: "formats", license: "licenses" } as const;

function arrayField(group: string): (typeof ARRAY_FIELD)[keyof typeof ARRAY_FIELD] | null {
  return (ARRAY_FIELD as Record<string, (typeof ARRAY_FIELD)[keyof typeof ARRAY_FIELD]>)[group] ?? null;
}

export function isActive(f: FilterSpec, group: string, value: string): boolean {
  const field = arrayField(group);
  if (field) return (f[field] ?? []).includes(value);
  switch (group) {
    case "rigged":
      return f.rigged === (value === "true") && f.rigged != null;
    case "animated":
      return f.animated === (value === "true") && f.animated != null;
    case "tileSize":
      return f.tileSize != null && String(f.tileSize) === value;
    case "status":
      return f.status != null && f.status === value;
    default:
      return (f.facets ?? []).some(([n, v]) => n === group && v === value);
  }
}

export function toggleFilter(f: FilterSpec, group: string, value: string): FilterSpec {
  const on = isActive(f, group, value);
  const field = arrayField(group);
  if (field) {
    const cur = f[field] ?? [];
    const next = on ? cur.filter((v) => v !== value) : [...cur, value];
    return { ...f, [field]: next.length ? next : undefined };
  }
  switch (group) {
    case "rigged":
    case "animated":
      return { ...f, [group]: on ? null : value === "true" };
    case "tileSize":
      return { ...f, tileSize: on ? null : Number(value) };
    case "status":
      return { ...f, status: on ? null : (value as FilterSpec["status"]) };
    default: {
      const cur = f.facets ?? [];
      const next = on ? cur.filter(([n, v]) => !(n === group && v === value)) : [...cur, [group, value] as [string, string]];
      return { ...f, facets: next.length ? next : undefined };
    }
  }
}

export interface Chip {
  group: string;
  value: string;
  label: string;
}

export function activeChips(f: FilterSpec): Chip[] {
  const out: Chip[] = [];
  for (const g of Object.keys(ARRAY_FIELD)) for (const v of f[ARRAY_FIELD[g as keyof typeof ARRAY_FIELD]] ?? []) out.push({ group: g, value: v, label: v });
  if (f.rigged != null) out.push({ group: "rigged", value: String(f.rigged), label: f.rigged ? "rigged" : "not rigged" });
  if (f.animated != null) out.push({ group: "animated", value: String(f.animated), label: f.animated ? "animated" : "not animated" });
  if (f.tileSize != null) out.push({ group: "tileSize", value: String(f.tileSize), label: `${f.tileSize} px tiles` });
  if (f.status != null) out.push({ group: "status", value: f.status, label: f.status });
  for (const [n, v] of f.facets ?? []) out.push({ group: n, value: v, label: `${n}: ${v}` });
  if (f.folder) out.push({ group: "folder", value: f.folder, label: `folder: ${f.folder}` });
  return out;
}

export function removeChip(f: FilterSpec, c: Chip): FilterSpec {
  if (c.group === "folder") return { ...f, folder: null };
  return toggleFilter(f, c.group, c.value);
}

export function hasFilters(f: FilterSpec): boolean {
  return activeChips(f).length > 0;
}
