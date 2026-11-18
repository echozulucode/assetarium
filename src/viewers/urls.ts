// Every viewer URL goes through here. The UI never builds a file path: URLs come from
// `backend.packUrl` only. In mock mode (a plain browser, no protocol handler) the bytes come from
// generated fixtures instead, so each viewer can be exercised without Rust.
import type { PackFile, ViewerSource } from "../api/types";
import { backend } from "../app/backendRef";
import { fixtureUrl, type FixtureRole } from "./fixtures";

export function viewerUrl(file: PackFile, role: FixtureRole): string {
  const b = backend();
  return b.kind === "mock" ? fixtureUrl(role) : b.packUrl(file);
}

/** The format the loaders should use: the mock serves generated glb whatever the asset claims. */
export function modelFormat(v: Pick<ViewerSource, "format">): string {
  return backend().kind === "mock" ? "glb" : (v.format ?? "glb").toLowerCase();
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
