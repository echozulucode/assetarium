// WP-68 unit tests: the add-pack form rules, and the add-pack, packs and new-catalog dialogs
// against the mock backend.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../api/mock";
import { suggestFor } from "../api/mocklib/packs";
import type { AddPackRequest } from "../api/types";
import { AddPackDialog } from "../components/AddPackDialog";
import { NewCatalogDialog } from "../components/NewCatalogDialog";
import { PacksDialog } from "../components/PacksDialog";
import { ignoreProblem, isAbsolutePath, joinPath, licenseProblem, packIdProblem, packStage, splitIgnore, versionProblem, withIgnore } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { setBackend } from "./backendRef";
import { useDialogs } from "./dialogs";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

describe("add-pack form rules", () => {
  it("pack IDs follow asset-core PackId", () => {
    expect(packIdProblem("kenney-3d")).toBeNull();
    expect(packIdProblem("a")).toMatch(/2 to 48/);
    expect(packIdProblem("x".repeat(49))).toMatch(/2 to 48/);
    expect(packIdProblem("Kenney")).toMatch(/lowercase/);
    expect(packIdProblem("-kenney")).toMatch(/starting/);
    expect(packIdProblem("my pack")).toMatch(/lowercase/);
    expect(packIdProblem("con")).toMatch(/reserved/);
    expect(packIdProblem("dungeon", ["dungeon"])).toMatch(/already/);
    expect(packIdProblem("")).toMatch(/Enter/);
  });
  it("versions follow ReleaseVersion", () => {
    expect(versionProblem("6.1")).toBeNull();
    expect(versionProblem("41.4")).toBeNull();
    expect(versionProblem("1.0.0-beta+2")).toBeNull();
    expect(versionProblem("V2")).toBeNull(); // lower-cased by the core
    expect(versionProblem("1.")).toMatch(/dot/);
    expect(versionProblem("")).toMatch(/Enter/);
    expect(versionProblem(".1")).toMatch(/starting/);
    expect(versionProblem("x".repeat(33))).toMatch(/32/);
  });
  it("licence, ignore patterns and paths", () => {
    expect(licenseProblem("")).toBeNull();
    expect(licenseProblem("CC0-1.0")).toBeNull();
    expect(licenseProblem("MIT OR Apache-2.0")).toBeNull();
    expect(licenseProblem("<script>")).toMatch(/SPDX/);
    expect(splitIgnore(" *.url \n\n okf/** ")).toEqual(["*.url", "okf/**"]);
    expect(ignoreProblem("a\\b")).toMatch(/Use \//);
    expect(withIgnore("*.url", "okf/**")).toBe("*.url\nokf/**");
    expect(withIgnore("*.url\nokf/**", "okf/**")).toBe("*.url\nokf/**");
    expect(joinPath("C:\\ga\\Kenney", "3D assets")).toBe("C:\\ga\\Kenney\\3D assets");
    expect(joinPath("/ga/kenney/", "Audio")).toBe("/ga/kenney/Audio");
    expect(isAbsolutePath("C:\\x")).toBe(true);
    expect(isAbsolutePath("\\\\server\\share")).toBe(true);
    expect(isAbsolutePath("/home/x")).toBe(true);
    expect(isAbsolutePath("relative\\x")).toBe(false);
    expect(packStage("hash")).toBe("hashing");
  });
  it("the mock suggests what the backend suggests (catalog_admin tests)", () => {
    expect(suggestFor("/ga/Kenney Game Assets All-in-1 3.5.0/3D assets", [])).toEqual({ pack: "kenney-3d-assets", title: "Kenney 3D assets", version: "3.5.0", rules: "kenney" });
    expect(suggestFor("/ga/The Complete KayKit Collection v6.1", []).pack).toBe("complete-kaykit-collection");
    expect(suggestFor("C:\\ga\\modernexteriors-win", ["limezu-modernexteriors"])).toMatchObject({ pack: "limezu-modernexteriors-2", rules: "limezu", version: null });
    expect(suggestFor("/ga/__", []).pack).toBe("pack");
  });
});

// ---- dialogs -------------------------------------------------------------------------------------

let root: Root | null = null;
let host: HTMLElement | null = null;

function mount(el: React.ReactElement): void {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(el));
}

async function until(cond: () => boolean, what: string): Promise<void> {
  for (let i = 0; i < 200; i++) {
    if (cond()) return;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 5));
    });
  }
  throw new Error(`timed out waiting for ${what}`);
}

const $ = <T extends Element = HTMLElement>(sel: string): T | null => document.body.querySelector(sel) as T | null;
const byText = (sel: string, text: string) => [...document.body.querySelectorAll<HTMLElement>(sel)].find((b) => b.textContent?.includes(text));

function typeInto(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value);
  act(() => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const click = (el: HTMLElement | undefined | null) => act(() => el!.click());

beforeEach(async () => {
  useDialogs.setState({ addPack: null, packsOpen: false, newCatalogOpen: false });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
});

async function withMock(mode: "empty" | "default" = "default") {
  const mock = createMockBackend({ count: 50, mode });
  const addPack = vi.fn(mock.addPack);
  setBackend({ ...mock, addPack });
  await mock.onEvent((e) => useApp.getState().onEvent(e));
  await useApp.getState().init();
  return { mock, addPack };
}

describe("add-pack dialog", () => {
  it("preflights the folder, prefills the form, offers to ignore a nested repository and starts the job", async () => {
    const { addPack } = await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack("C:\\ga\\The Complete KayKit Collection v6.1"));
    await until(() => !!$("[data-testid=preflight]"), "preflight");
    expect($<HTMLInputElement>("[aria-label='Pack ID']")!.value).toBe("complete-kaykit-collection");
    expect($<HTMLInputElement>("[aria-label='Version']")!.value).toBe("6.1");
    expect($<HTMLSelectElement>("[aria-label='Rule pack']")!.value).toBe("kaykit");
    expect($("[data-note=nested_repo]")).not.toBeNull();
    expect($("[data-note=walk_truncated]")).not.toBeNull();
    click(byText("button", "Ignore it"));
    expect($<HTMLTextAreaElement>("[aria-label='Ignore patterns']")!.value).toBe("okf-kaykit-assets/**");
    expect(byText("button", "Ignored")).toBeTruthy();
    typeInto($<HTMLInputElement>("[aria-label='Pack ID']")!, "kaykit-complete");
    typeInto($<HTMLInputElement>("[aria-label='License']")!, "CC0-1.0");
    expect($<HTMLInputElement>("[aria-label='Then analyze, render thumbnails and classify']")!.checked).toBe(true);
    click($<HTMLButtonElement>("[data-testid=add-pack-submit]"));
    await until(() => !useDialogs.getState().addPack, "dialog closes");
    expect(addPack).toHaveBeenCalledTimes(1);
    const req = addPack.mock.calls[0][0] as AddPackRequest;
    expect(req).toMatchObject({ dir: "C:\\ga\\The Complete KayKit Collection v6.1", pack: "kaykit-complete", version: "6.1", rules: "kaykit", license: "CC0-1.0", ignore: ["okf-kaykit-assets/**"], chain: true, sha256: false });
    await until(() => useApp.getState().jobs.some((j) => j.job === "pack" && j.state === "running"), "pack job running");
    await useApp.getState().cancelJob("pack");
  });

  it("blocks a folder inside the catalog and validates the pack ID", async () => {
    await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack("C:\\mock\\catalog\\packs"));
    await until(() => !!$("[data-testid=preflight]"), "preflight");
    expect($("[data-note=inside_catalog]")).not.toBeNull();
    expect($("[aria-label='Pack ID']")).toBeNull();
    expect($<HTMLButtonElement>("[data-testid=add-pack-submit]")!.disabled).toBe(true);

    const dir = $<HTMLInputElement>("#add-pack-dir")!;
    typeInto(dir, "D:\\assets\\Props");
    click(byText("button", "Check"));
    await until(() => !!$("[aria-label='Pack ID']"), "form");
    const taken = useApp.getState().state!.catalog!.packs[0].pack;
    typeInto($<HTMLInputElement>("[aria-label='Pack ID']")!, taken);
    expect(document.body.textContent).toContain("already has a pack with this ID");
    expect($<HTMLButtonElement>("[data-testid=add-pack-submit]")!.disabled).toBe(true);
    typeInto($<HTMLInputElement>("[aria-label='Pack ID']")!, "props");
    typeInto($<HTMLInputElement>("[aria-label='Version']")!, "1.");
    expect($<HTMLButtonElement>("[data-testid=add-pack-submit]")!.disabled).toBe(true);
    typeInto($<HTMLInputElement>("[aria-label='Version']")!, "1.0");
    expect($<HTMLButtonElement>("[data-testid=add-pack-submit]")!.disabled).toBe(false);
  });

  it("suggests each top folder of a Kenney bundle as its own pack", async () => {
    await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack("C:\\ga\\Kenney Game Assets All-in-1 3.5.0"));
    await until(() => !!$("[data-note=kenney_bundle_root]"), "kenney note");
    click(byText("button", "Use “3D assets”"));
    await until(() => $<HTMLInputElement>("[aria-label='Pack ID']")?.value === "kenney-3d-assets", "sub-folder preflight");
    expect($<HTMLInputElement>("#add-pack-dir")!.value).toBe("C:\\ga\\Kenney Game Assets All-in-1 3.5.0\\3D assets");
    expect($<HTMLInputElement>("[aria-label='Version']")!.value).toBe("3.5.0");
    expect($<HTMLInputElement>("[aria-label='Title']")!.value).toBe("Kenney 3D assets");
    expect($("[data-note=kenney_bundle_root]")).toBeNull();
  });
});

describe("packs dialog", () => {
  it("lists packs with root status and locates a missing folder", async () => {
    await withMock();
    mount(<PacksDialog />);
    act(() => useDialogs.getState().openPacks());
    await until(() => !!$("tr[data-root=missing]"), "a missing root");
    const row = $("tr[data-root=missing]")!;
    const pack = row.getAttribute("data-pack")!;
    expect(document.body.querySelectorAll("tr[data-root=available]").length).toBeGreaterThan(0);
    click(byText("button", "Locate…"));
    const input = $<HTMLInputElement>("[aria-label='New folder']")!;
    typeInto(input, "D:\\other\\place");
    click(byText("button", "Verify and use"));
    await until(() => !!$("[data-testid=locate] [role=alert]"), "sample mismatch");
    expect($("[data-testid=locate] [role=alert]")!.textContent).toContain("do not match");
    typeInto(input, "E:\\packs\\moved");
    click(byText("button", "Verify and use"));
    await until(() => $(`tr[data-pack='${pack}']`)?.getAttribute("data-root") === "available", "located");
    expect(document.body.textContent).toContain("E:\\packs\\moved");
  });
});

describe("new catalog dialog", () => {
  it("creates and opens an empty catalog, with git init offered when git is found", async () => {
    await withMock("empty");
    expect(useApp.getState().state!.setupNeeded).toBe(true);
    mount(<NewCatalogDialog />);
    act(() => useDialogs.getState().openNewCatalog());
    await until(() => !!$("[data-testid=git-option] input[type=checkbox]"), "git option");
    expect($<HTMLInputElement>("[data-testid=git-option] input")!.checked).toBe(true);
    typeInto($<HTMLInputElement>("#new-catalog-dir")!, "relative\\cat");
    expect(document.body.textContent).toContain("Enter the full path");
    typeInto($<HTMLInputElement>("#new-catalog-dir")!, "C:\\Projects\\my-catalog");
    click(byText("button", "Create and open"));
    await until(() => !useDialogs.getState().newCatalogOpen, "dialog closes");
    const st = useApp.getState().state!;
    expect(st.setupNeeded).toBe(false);
    expect(st.catalog!.path).toBe("C:\\Projects\\my-catalog");
    expect(st.catalog!.packs).toEqual([]);
  });
});

describe("app store", () => {
  it("refreshes the app state once when the pack job ends", async () => {
    await withMock();
    const refresh = vi.spyOn(useApp.getState(), "refresh");
    const base = { job: "pack" as const, done: 0, total: 0, pack: "p", message: null };
    useApp.getState().onEvent({ type: "job-progress", ...base, state: "running" });
    expect(refresh).not.toHaveBeenCalled();
    useApp.getState().onEvent({ type: "job-progress", ...base, state: "done", message: "added p 1: 1 files, 1 assets" });
    expect(refresh).toHaveBeenCalledTimes(1);
    useApp.getState().onEvent({ type: "job-progress", ...base, state: "done" });
    expect(refresh).toHaveBeenCalledTimes(1);
    refresh.mockRestore();
  });
});
