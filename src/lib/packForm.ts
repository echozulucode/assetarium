// Add-pack form rules (WP-68). The backend validates again with the core's own types; these mirror
// asset-core `PackId` (`^[a-z0-9][a-z0-9-]{1,47}$`, not a Windows device name) and
// `ReleaseVersion` (lower-cased, `^[0-9a-z][0-9a-z.+_-]{0,31}$`, not ending with `.`).

const DEVICE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/;

function isDevice(s: string): boolean {
  return DEVICE.test(s.split(".")[0].toLowerCase());
}

/** Why `id` is not a valid pack ID, or null. */
export function packIdProblem(id: string, taken: readonly string[] = []): string | null {
  const s = id.trim();
  if (!s) return "Enter a pack ID.";
  if (s.length < 2 || s.length > 48) return "Use 2 to 48 characters.";
  if (!/^[a-z0-9][a-z0-9-]*$/.test(s)) return "Use lowercase letters, digits and hyphens, starting with a letter or digit.";
  if (isDevice(s)) return "That name is reserved on Windows.";
  if (taken.includes(s)) return "This catalog already has a pack with this ID.";
  return null;
}

/** Why `v` is not a valid release version, or null. */
export function versionProblem(v: string): string | null {
  const s = v.trim().toLowerCase();
  if (!s) return "Enter the release version (for example 1.0.0).";
  if (s.length > 32) return "Use at most 32 characters.";
  if (!/^[0-9a-z][0-9a-z.+_-]*$/.test(s)) return "Use letters, digits and . + _ -, starting with a letter or digit.";
  if (s.endsWith(".")) return "A version cannot end with a dot.";
  if (isDevice(s)) return "That name is reserved on Windows.";
  return null;
}

/** Why `l` is not an SPDX-looking licence expression, or null (empty is fine: optional). */
export function licenseProblem(l: string): string | null {
  const s = l.trim();
  if (!s) return null;
  if (s.length > 64 || !/^[A-Za-z0-9.+\-() ]+$/.test(s)) return "Use an SPDX identifier such as CC0-1.0.";
  return null;
}

/** One ignore glob per line; blank lines dropped, backslashes refused by `ignoreProblem`. */
export function splitIgnore(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
}

export function ignoreProblem(text: string): string | null {
  for (const g of splitIgnore(text)) {
    if (g.includes("\\")) return `Use / between folders: ${g}`;
    if (g.length > 256) return "An ignore pattern is longer than 256 characters.";
  }
  return null;
}

/** Add `glob` to the ignore text unless present. */
export function withIgnore(text: string, glob: string): string {
  const lines = splitIgnore(text);
  if (lines.includes(glob)) return text;
  return [...lines, glob].join("\n");
}

/** `C:\a\b` or `/a/b` -> `b`; `C:\a\b` + `c` -> `C:\a\b\c` (separator of the parent). */
export function baseName(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? path;
}

export function joinPath(parent: string, child: string): string {
  const sep = parent.includes("\\") ? "\\" : "/";
  return parent.replace(/[\\/]+$/, "") + sep + child;
}

/** A folder path from the UI: absolute (Windows drive or UNC, or `/`). */
export function isAbsolutePath(p: string): boolean {
  const s = p.trim();
  return /^[A-Za-z]:[\\/]/.test(s) || s.startsWith("\\\\") || s.startsWith("/");
}

/** Readable byte count (1 decimal from KB up). */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(1)} ${units[i]}`;
}

/** Stage of the `pack` job (its `message` while running) as status-bar text. */
export function packStage(stage: string | null | undefined): string {
  switch (stage) {
    case "walk":
      return "listing files";
    case "hash":
      return "hashing";
    case "refs":
      return "reading references";
    case "analyze":
      return "analyzing";
    case "thumbs":
      return "rendering thumbnails";
    case "classify":
      return "classifying";
    default:
      return "working";
  }
}
