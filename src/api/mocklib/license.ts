// Mock licence detection (WP-71U, contract v5 §19.24.3): a deterministic stand-in for
// asset_catalog::license::detect, from the typed folder path alone (no file system in the
// browser). Folder names choose the case:
//   "kaykit"                 License.txt, CC0 1.0 wording            -> suggested CC0-1.0
//   "kenney"                 License.txt, "Creative Commons Zero, CC0" -> suggested CC0-1.0
//   "cc-by" / "attribution"  LICENSE.md, CC BY 4.0 wording          -> suggested CC-BY-4.0
//   "limezu" / "modern"      a PDF licence and a read-me            -> candidates, no suggestion
//   "mixed" / "ambiguous"    two licence files that disagree        -> ambiguous, no suggestion
//   anything else            no licence file
// The evidence strings are invented sample wording, not text from any pack.
import type { LicenseCandidate, LicenseDetection, ListingPreflight } from "../types";

const cand = (path: string, bytes: number, kind: LicenseCandidate["kind"], suggested?: string, evidence?: string): LicenseCandidate => ({ path, bytes, kind, ...(suggested ? { suggested } : {}), ...(evidence ? { evidence } : {}) });

const CC0_KAYKIT = cand("License.txt", 1204, "license", "CC0-1.0", "…this asset pack is released under creative commons zero v1.0 universal (cc0). see https://creativecommons.org/publicdomain/zero/1.0/ …");
const CC0_KENNEY = cand("License.txt", 812, "license", "CC0-1.0", "…license: (creative commons zero, cc0) http://creativecommons.org/publicdomain/zero/1.0/ you may use these assets in personal and commercial projects…");
const CC_BY = cand("LICENSE.md", 2210, "license", "CC-BY-4.0", "…licensed under a creative commons attribution 4.0 international license (https://creativecommons.org/licenses/by/4.0/)…");

/** The detection the mock "finds" for a folder (its name decides). `null` = no licence file. */
export function mockDetect(folder: string): LicenseDetection | null {
  const name = folder.replace(/[\\/]+$/, "").split(/[\\/]/).slice(-3).join("/").toLowerCase();
  if (/mixed|ambiguous/.test(name))
    return { candidates: [cand("LICENSE-CC0.txt", 980, "license", "CC0-1.0", "…creative commons zero (cc0)…"), cand("Textures/LICENSE-CC-BY.txt", 1730, "license", "CC-BY-4.0", "…attribution 4.0 international…")], ambiguous: true, complete: true };
  if (/kaykit/.test(name)) return { candidates: [CC0_KAYKIT], suggested: "CC0-1.0", suggestedFile: CC0_KAYKIT.path, ambiguous: false, complete: true };
  if (/kenney/.test(name)) return { candidates: [CC0_KENNEY], suggested: "CC0-1.0", suggestedFile: CC0_KENNEY.path, ambiguous: false, complete: true };
  if (/cc-by|attribution/.test(name)) return { candidates: [CC_BY], suggested: "CC-BY-4.0", suggestedFile: CC_BY.path, ambiguous: false, complete: true };
  if (/limezu|modern/.test(name)) return { candidates: [cand("License (read me).pdf", 48_311, "pdf"), cand("Read Me.txt", 1_402, "readme", undefined, "…you can use this asset in commercial projects; you can't resell or redistribute it, even modified…")], ambiguous: false, complete: true };
  return null;
}

/** The detection shown for a pack folder already in the catalog: the folder name's case, else a
 *  License.txt whose wording matches the recorded licence (no licence recorded: none found). */
export function mockPackDetect(root: string, recorded: string | undefined): LicenseDetection {
  const d = mockDetect(root);
  if (d) return d;
  if (!recorded) return { candidates: [], ambiguous: false, complete: true };
  const c = cand("License.txt", 1_100, "license", recorded, `…these assets are licensed under ${recorded.toLowerCase()}…`);
  return { candidates: [c], suggested: recorded, suggestedFile: c.path, ambiguous: false, complete: true };
}

/** A listing names files only: candidates by name, never a suggestion (§19.24.3). */
export function mockListingLicense(file: string, refs: string | null): ListingPreflight["license"] {
  const d = mockDetect(refs ?? file.replace(/[\\/][^\\/]*$/, ""));
  return { candidates: (d?.candidates ?? [cand("License.txt", 1204, "license")]).map(({ path, bytes, kind }) => ({ path, bytes, kind })), ambiguous: false, complete: true };
}
