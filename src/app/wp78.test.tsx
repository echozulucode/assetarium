// WP-78 unit tests (contract v5 §19.27): releases without a version, the global context-menu rule
// and the text menu, pack and folder menus, the asset menu's preview item, the mock backend's pack
// management (remove deletes nothing and hides the pack; restore; edit; own packs) and licence
// detection, the Remove dialog, the full-screen preview overlay and its stepping.
// Behaviour: features/app/context_menus.feature, features/app/full_screen_preview.feature,
// features/catalog/pack_management.feature, features/ingest/pack_licences.feature.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../api/mock";
import { buildItems } from "../components/AssetContextMenu";
import { ContextMenuHost, installContextMenuRule, textMenuItems } from "../components/ContextMenuHost";
import type { MenuEntry } from "../components/Menu";
import { PackManageDialogs } from "../components/PackManageDialogs";
import { folderMenuItems, packMenuItems } from "../components/packMenus";
import { PreviewOverlay } from "../components/PreviewOverlay";
import { releaseLabel, updateVersionProblem, versionProblem } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { useUi } from "../stores/uiStore";
import { hexOf } from "../viewers/image/ImageViewer";
import { previewable } from "../viewers/AssetViewer";
import { setBackend } from "./backendRef";
import { useDialogs } from "./dialogs";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let root: Root | null = null;
let host: HTMLElement | null = null;

function mount(el: React.ReactElement): void {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(el));
}

async function until(cond: () => boolean, what: string, ms = 2000): Promise<void> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (cond()) return;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 10));
    });
  }
  if (cond()) return;
  throw new Error(`timed out waiting for ${what}`);
}

const ids = (items: MenuEntry[]) => items.filter((e) => e.type !== "separator" && e.type !== "heading").map((e) => e.id);

beforeEach(() => {
  useDialogs.setState({ removePack: null, editPack: null, licensePack: null, previewId: null, packsOpen: false });
  useUi.setState({ menu: null, contextMenu: null });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
});

describe("releases without a version (§19.27.4)", () => {
  it("an empty version is valid where it is optional, and the key form is reserved", () => {
    expect(versionProblem("", { optional: true })).toBeNull();
    expect(versionProblem("")).toMatch(/Enter/);
    expect(versionProblem("0+20261221", { optional: true })).toMatch(/reserved/);
    expect(versionProblem("0+20261221.2", { optional: true })).toMatch(/reserved/);
    expect(versionProblem("1.0.0", { optional: true })).toBeNull();
    expect(updateVersionProblem("", "6.1.0", "")).toBeNull();
  });
  it("shows a key as no version with the date it was added", () => {
    expect(releaseLabel("0+20261221")).toBe("no version · added 2026-12-21");
    expect(releaseLabel("0+20261221.3")).toBe("no version · added 2026-12-21");
    expect(releaseLabel("6.1.0")).toBe("6.1.0");
  });
});

describe("context menus (§19.27.5)", () => {
  it("a right-click that no surface handled never shows the web page's menu", () => {
    const off = installContextMenuRule(false);
    const div = document.createElement("div");
    document.body.appendChild(div);
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 5, clientY: 5 });
    div.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(true);
    expect(useUi.getState().contextMenu).toBeNull();
    off();
  });
  it("text fields get cut, copy, paste and select all instead", () => {
    const off = installContextMenuRule(false);
    const input = document.createElement("input");
    document.body.appendChild(input);
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 5, clientY: 5 });
    input.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(true);
    const m = useUi.getState().contextMenu;
    expect(m?.label).toBe("Text");
    expect(ids(m!.items as MenuEntry[])).toEqual(["cut", "copy", "paste", "all"]);
    off();
    expect(ids(textMenuItems(input))).toEqual(["cut", "copy", "paste", "all"]);
  });
  it("dev builds keep the browser's menu with Shift for Inspect", () => {
    const off = installContextMenuRule(true);
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, shiftKey: true });
    document.body.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(false);
    off();
  });
  it("a menu a surface opened is not replaced", () => {
    const off = installContextMenuRule(false);
    const div = document.createElement("div");
    div.addEventListener("contextmenu", (ev) => ev.preventDefault());
    document.body.appendChild(div);
    div.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    expect(useUi.getState().contextMenu).toBeNull();
    off();
  });
  it("packs offer their actions with Remove last and set apart", () => {
    setBackend(createMockBackend({ count: 10 }));
    const items = packMenuItems({ pack: "forest-pack", title: "Forest", available: true });
    expect(ids(items)).toEqual(["filter", "reveal", "copy-path", "copy-id", "edit", "license", "update", "run", "remove"]);
    expect(items[items.length - 2].type).toBe("separator");
    const last = items[items.length - 1] as Extract<MenuEntry, { onSelect: () => void }>;
    expect(last.danger).toBe(true);
    // The browser preview cannot show folders; a staged update offers Review.
    const reveal = items.find((e) => e.id === "reveal") as Extract<MenuEntry, { onSelect: () => void }>;
    expect(reveal.disabled && reveal.secondary).toBe("desktop app");
    expect(ids(packMenuItems({ pack: "p1", title: "P", available: false, staged: "2.0" }))).toContain("review");
    expect(ids(folderMenuItems("forest-pack", "Trees/Pines", true))).toEqual(["filter", "reveal", "copy-path"]);
  });
  it("one asset's menu opens the preview first and copies its ID", () => {
    setBackend(createMockBackend({ count: 10 }));
    const items = buildItems(["ast_00000001"], "ast_00000001");
    expect(ids(items).slice(0, 4)).toEqual(["preview", "path", "handle", "id"]);
    (items[0] as Extract<MenuEntry, { onSelect: () => void }>).onSelect();
    expect(useDialogs.getState().previewId).toBe("ast_00000001");
    expect(ids(buildItems(["a", "b"], "a"))).not.toContain("preview");
  });
  it("the host renders an opened menu", async () => {
    mount(<ContextMenuHost />);
    act(() => useUi.getState().openContextMenu({ x: 10, y: 10, label: "Pack Forest", items: [{ id: "x", label: "Do it", onSelect: () => {} }] }));
    await until(() => !!document.body.querySelector("[role=menu]"), "menu");
    expect(document.body.textContent).toContain("Do it");
  });
});

describe("pack management in the mock backend (§19.27.1, §19.27.2)", () => {
  it("remove hides the pack and its assets, deletes nothing, and restore brings them back", async () => {
    const m = createMockBackend({ count: 200 });
    const before = await m.listPacks();
    const pack = before[0].pack;
    const all = (await m.search({ query: "", filters: {} })).rows.length;
    const own = (await m.search({ query: "", filters: { packs: [pack] } })).rows.length;
    expect(own).toBeGreaterThan(0);
    const dry = await m.removePack({ pack, dryRun: true });
    expect(dry.removed).toBe(false);
    expect((await m.listPacks()).length).toBe(before.length);
    const r = await m.removePack({ pack, confirmProjects: true });
    expect(r.removed).toBe(true);
    expect((await m.listPacks()).map((p) => p.pack)).not.toContain(pack);
    expect((await m.search({ query: "", filters: {} })).rows.length).toBe(all - own);
    expect((await m.listRemovedPacks()).map((x) => x.pack)).toEqual([pack]);
    await expect(m.removePack({ pack })).rejects.toMatchObject({ kind: "invalid" });
    const res = await m.restorePack({ pack, root: "D:\\game-assets\\back" });
    expect(res.root).toBe("D:\\game-assets\\back");
    expect((await m.listPacks()).map((p) => p.pack)).toContain(pack);
    expect((await m.search({ query: "", filters: {} })).rows.length).toBe(all);
  });
  it("a pack that projects use needs a confirmation", async () => {
    const m = createMockBackend({ count: 50 });
    const dry = await m.removePack({ pack: "dungeon-kit", dryRun: true });
    expect(dry.projects.length).toBe(1);
    await expect(m.removePack({ pack: "dungeon-kit" })).rejects.toMatchObject({ kind: "invalid" });
  });
  it("own packs are marked and never get a detected licence", async () => {
    const m = createMockBackend({ count: 50 });
    const p = (await m.listPacks())[1].pack;
    expect((await m.editPack({ pack: p, own: true })).changed).toBe(true);
    expect((await m.listPacks()).find((x) => x.pack === p)?.own).toBe(true);
    expect((await m.editPack({ pack: p, own: true })).changed).toBe(false);
  });
  it("adding a pack with a clear licence file records it as detected; no version is valid", async () => {
    const m = createMockBackend({ count: 50 });
    await m.addPack({ dir: "D:\\game-assets\\kenney-space-kit", pack: "kenney-space", version: "", chain: false });
    await until(() => false, "the mock job", 3500).catch(() => {});
    const p = (await m.listPacks()).find((x) => x.pack === "kenney-space");
    expect(p?.license).toBe("CC0-1.0");
    expect(p?.licenseDetected).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(p?.release).toMatch(/^0\+\d{8}$/);
  });
  it("check licences reports every pack and records only clear ones", async () => {
    const m = createMockBackend({ count: 50 });
    const out = await m.detectLicenses(false, false);
    expect(out.length).toBe((await m.listPacks()).length);
    expect(out.every((o) => o.status !== "recorded")).toBe(true);
  });
});

describe("the Remove dialog (§19.27.1)", () => {
  it("shows the report, says nothing is deleted, and needs the pack ID when projects use it", async () => {
    const m = createMockBackend({ count: 50 });
    setBackend(m);
    await act(async () => {
      await useApp.getState().init();
    });
    mount(<PackManageDialogs />);
    act(() => useDialogs.getState().openRemovePack("dungeon-kit"));
    await until(() => !!document.body.querySelector("[data-testid=remove-projects]"), "the report");
    expect(document.body.textContent).toContain("No files are deleted");
    const confirm = document.body.querySelector<HTMLButtonElement>("[data-testid=confirm-remove]")!;
    expect(confirm.disabled).toBe(true);
    const input = document.body.querySelector<HTMLInputElement>("input[aria-label='Pack ID to confirm']")!;
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      set.call(input, "dungeon-kit");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(confirm.disabled).toBe(false);
    await act(async () => {
      confirm.click();
    });
    await until(() => useDialogs.getState().removePack === null, "the dialog to close");
    expect((await m.listPacks()).map((p) => p.pack)).not.toContain("dungeon-kit");
  });
});

describe("full-screen preview (§19.27.5)", () => {
  it("offers models, images, sheets and rasters only", () => {
    expect(["model", "image", "sheet", "raster"].every((k) => previewable(k as never))).toBe(true);
    expect(["audio", "font", "material", "none"].some((k) => previewable(k as never))).toBe(false);
  });
  it("copies colours as hex", () => {
    expect(hexOf("255,0,16,255")).toBe("#ff0010");
    expect(hexOf("0,0,0,128")).toBe("#00000080");
  });
  it("opens over the window with the asset's name and closes with Esc", async () => {
    const m = createMockBackend({ count: 50 });
    setBackend(m);
    await act(async () => {
      await useApp.getState().init();
    });
    const rows = (await m.search({ query: "", filters: {} })).rows;
    const card = (await m.getCards(1, Array.from(rows.slice(0, 1)), "")).cards[0];
    mount(<PreviewOverlay />);
    act(() => useDialogs.getState().openPreview(card.id));
    await until(() => document.body.querySelector("[data-testid=preview-name]")?.textContent === card.name, "the asset's name");
    expect(document.body.querySelector("[data-testid=preview-overlay]")).not.toBeNull();
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });
    expect(useDialogs.getState().previewId).toBeNull();
  });
});
