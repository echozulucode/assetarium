// Every viewer URL goes through here. The UI never builds a file path: URLs come from
// `backend.packUrl` only. In mock mode (a plain browser, no protocol handler) the bytes come from
// generated fixtures instead, so each viewer can be exercised without Rust.
import type { PackFile, ViewerSource } from "../api/types";
import { backend } from "../app/backendRef";
import { fixtureUrl, type FixtureRole } from "./fixtures";

/** Model formats whose mock bytes come from the mock backend's `packUrl` (generated STL and 3DS
 *  of the format samples, WP-72U) rather than from the shared glb fixture. */
const MOCK_OWN_BYTES = new Set(["stl", "3ds"]);
const extOf = (rel: string) => rel.slice(rel.lastIndexOf(".") + 1).toLowerCase();

export function viewerUrl(file: PackFile, role: FixtureRole): string {
  const b = backend();
  if (b.kind !== "mock" || (role === "model" && MOCK_OWN_BYTES.has(extOf(file.rel)))) return b.packUrl(file);
  // The mock serves a few generated files itself as `blob:` URLs (the TSX sample's tileset image).
  const own = b.packUrl(file);
  return own.startsWith("blob:") ? own : fixtureUrl(role);
}

/** The format the loaders should use: the mock serves generated glb whatever the asset claims,
 *  except for the STL and 3DS samples, whose own bytes it generates. */
export function modelFormat(v: Pick<ViewerSource, "format">): string {
  const f = (v.format ?? "glb").toLowerCase();
  return backend().kind === "mock" && !MOCK_OWN_BYTES.has(f) ? "glb" : f;
}

/** The URL prefix every pack file of the active backend starts with (`http://pack.localhost/`,
 *  `pack://localhost/`, `<bridge>/pack/`); empty before the backend is set. */
export function packBase(): string {
  try {
    return backend().packUrl({ rel: "", packPath: "", size: 0 });
  } catch {
    return "";
  }
}
