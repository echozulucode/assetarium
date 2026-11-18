// Backend selection (WP-62 notes): inside Tauri -> tauri.ts; otherwise `VITE_BACKEND`
// (`bridge` | `mock`, default mock). The `?mock=...` URL switches are read by mock.ts.
import { isTauri, type Backend } from "./backend";

let instance: Promise<Backend> | null = null;

export function getBackend(): Promise<Backend> {
  if (!instance) {
    if (isTauri()) instance = import("./tauri").then((m) => m.createTauriBackend());
    else if (import.meta.env.VITE_BACKEND === "bridge") instance = import("./bridge").then((m) => m.createBridgeBackend());
    else instance = import("./mock").then((m) => m.createMockBackend());
  }
  return instance;
}
