// Import dialog helpers (pure): the `import_into_project` items and the project's display name.
import type { AssetId, ImportItem } from "../api/types";

/** A project-relative destination folder as typed: `\` -> `/`, no leading `./` or slashes; empty -> null. */
export function normalizeDest(raw: string): string | null {
  let d = raw.trim().replace(/\\/g, "/").replace(/\/{2,}/g, "/");
  while (d.startsWith("./")) d = d.slice(2);
  d = d.replace(/^\/+|\/+$/g, "");
  return d ? d : null;
}

/** One item per asset with the same format (null = the default order) and destination folder. */
export function importItems(ids: AssetId[], format: string | null, dest: string): ImportItem[] {
  const d = normalizeDest(dest);
  return ids.map((id) => ({ id, format: format || null, dest: d }));
}

/** Last path segment of a project folder (Windows or POSIX separators). */
export function projectName(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}
