// Hidden formats (WP-72U, contract v5 §19.25.6): the machine-local list of formats whose assets
// search leaves out (default meta, txt, url, xml; §19.25.8 item 3, §19.26.1), the dialog that edits
// it, and the alphabetical order every format list in the UI uses.
import { create } from "zustand";
import { errorMessage } from "../api/errors";
import { backend } from "../app/backendRef";
import { useApp } from "./appStore";
import { useSearch } from "./searchStore";
import { toast } from "./uiStore";

/** Hidden when `config.toml` has no `[search] hidden_formats` key (§19.25.8 item 3: Unity `.meta`;
 *  §19.26.1: TXT-only assets too). A machine that has saved the key keeps its own list. */
export const DEFAULT_HIDDEN_FORMATS = ["meta", "txt", "url", "xml"];
/** §19.25.6: lowercased, `^[a-z0-9][a-z0-9_-]{0,15}$`, at most 64 entries. */
export const FORMAT_ID = /^[a-z0-9][a-z0-9_-]{0,15}$/;
export const MAX_HIDDEN_FORMATS = 64;

/** Formats sort by their lowercase form, then byte order (never by count). */
export function compareFormats(a: string, b: string): number {
  const x = a.toLowerCase();
  const y = b.toLowerCase();
  if (x !== y) return x < y ? -1 : 1;
  return a < b ? -1 : a > b ? 1 : 0;
}

export function sortFormats<T>(items: readonly T[], key: (t: T) => string): T[] {
  return [...items].sort((p, q) => compareFormats(key(p), key(q)));
}

/** Split typed text into format IDs: commas or spaces, a leading dot dropped (".url" → "url"). */
export function parseFormatList(text: string): string[] {
  return text
    .split(/[\s,;]+/)
    .map((s) => s.trim().replace(/^\*?\./, "").toLowerCase())
    .filter(Boolean);
}

/** Lowercase, drop duplicates and invalid entries (reported), sort, cap at 64. */
export function normalizeFormats(input: readonly string[]): { formats: string[]; invalid: string[] } {
  const seen = new Set<string>();
  const invalid: string[] = [];
  for (const raw of input) {
    const f = raw.trim().toLowerCase();
    if (!f) continue;
    if (!FORMAT_ID.test(f)) invalid.push(raw);
    else seen.add(f);
  }
  return { formats: sortFormats([...seen], (s) => s).slice(0, MAX_HIDDEN_FORMATS), invalid };
}

/** "meta, txt, url, xml" for notes and menus. */
export function formatListText(formats: readonly string[]): string {
  return sortFormats(formats, (s) => s).join(", ");
}

interface HiddenFormatsStore {
  open: boolean;
  saving: boolean;
  error: string | null;
  openDialog(): void;
  close(): void;
  /** `setHiddenFormats`, then the app state takes the normalized list and the search runs again. */
  save(formats: string[]): Promise<boolean>;
}

export const useHiddenFormats = create<HiddenFormatsStore>((set) => ({
  open: false,
  saving: false,
  error: null,
  openDialog: () => set({ open: true, error: null }),
  close: () => set({ open: false, error: null }),
  async save(formats) {
    set({ saving: true, error: null });
    try {
      const saved = await backend().setHiddenFormats(normalizeFormats(formats).formats);
      const app = useApp.getState();
      if (app.state) useApp.setState({ state: { ...app.state, hiddenFormats: saved } });
      // The rows and counts change without a new catalog generation: drop cached counts, search again.
      useSearch.getState().rerun();
      set({ saving: false, open: false });
      toast.success("Hidden formats saved", saved.length ? `Hidden: ${formatListText(saved)}` : "No format is hidden.");
      return true;
    } catch (e) {
      set({ saving: false, error: errorMessage(e) });
      return false;
    }
  },
}));
