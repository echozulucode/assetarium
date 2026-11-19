// User-facing commands: call the backend and report the outcome as a toast.
import { errorMessage } from "../api/errors";
import type { AssetId } from "../api/types";
import { useApp } from "../stores/appStore";
import { toast } from "../stores/uiStore";
import { backend } from "./backendRef";

const preferred = () => useApp.getState().settings?.preferredFormat;

export async function writeClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  document.body.appendChild(ta);
  ta.select();
  document.execCommand("copy");
  ta.remove();
}

/** `copy_paths` returns the absolute paths (representation + companions); the UI writes the clipboard. */
export async function copyPaths(ids: AssetId[], format?: string): Promise<void> {
  if (ids.length === 0) return;
  try {
    const text = await backend().copyPaths(ids, format ?? preferred());
    await writeClipboard(text);
    toast.success(ids.length > 1 ? `Copied paths of ${ids.length} assets` : "Copied path");
  } catch (e) {
    toast.error("Couldn't copy path", errorMessage(e));
  }
}

export async function copyText(text: string, what: string): Promise<void> {
  try {
    await writeClipboard(text);
    toast.success(`Copied ${what}`);
  } catch (e) {
    toast.error(`Couldn't copy ${what}`, errorMessage(e));
  }
}

export async function revealAsset(id: AssetId, format?: string): Promise<void> {
  try {
    await backend().reveal(id, format ?? preferred());
  } catch (e) {
    toast.error("Couldn't show in Explorer", errorMessage(e));
  }
}

export async function dragAssets(ids: AssetId[]): Promise<void> {
  if (ids.length === 0) return;
  try {
    await backend().startDrag(ids, preferred());
  } catch (e) {
    toast.error("Couldn't start drag", errorMessage(e));
  }
}

export async function importAssets(project: string, ids: AssetId[], format?: string): Promise<void> {
  try {
    const r = await backend().importIntoProject(
      project,
      ids.map((id) => ({ id, format: format ?? null })),
    );
    const parts = [`${r.written.length} written`];
    if (r.skipped.length) parts.push(`${r.skipped.length} skipped`);
    if (r.kept.length) parts.push(`${r.kept.length} kept`);
    toast.success("Imported into project", parts.join(", "));
  } catch (e) {
    toast.error("Import failed", errorMessage(e));
  }
}
