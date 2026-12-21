// WP-69 unit tests: version order and update form rules, the Update pack dialog (preflight, staging
// job, report, tombstone gate acceptance, apply, discard), the add-from-listing form, the CLI
// dialog and the Packs view's update actions, against the mock backend.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBackend, type MockOptions } from "../api/mock";
import type { AddListingRequest, ApplyUpdateRequest, StageUpdateRequest } from "../api/types";
import { AddPackDialog } from "../components/AddPackDialog";
import { CliDialog } from "../components/CliDialog";
import { PacksDialog } from "../components/PacksDialog";
import { jobLabel } from "../components/StatusBar";
import { UpdatePackDialog } from "../components/UpdatePackDialog";
import { compareVersions, packStage, seqProblem, updateVersionProblem } from "../lib/packForm";
import { useApp } from "../stores/appStore";
import { backend, setBackend } from "./backendRef";
import { useDialogs } from "./dialogs";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

describe("update form rules", () => {
  it("orders versions as the backend does (asset-catalog natural_cmp tests)", () => {
    expect(compareVersions("1.10.0", "1.9.0")).toBe(1);
    expect(compareVersions("2.0", "10.0")).toBe(-1);
    expect(compareVersions("6.1.0", "5.0.0")).toBe(1);
    expect(compareVersions("1.01", "1.1")).toBe(0);
    expect(compareVersions("v2", "v2b")).toBe(-1);
    expect(compareVersions("a", "A")).toBe(0);
    expect(compareVersions("6.1", "6.1.0")).toBe(-1);
  });
  it("needs a newer version unless a sequence is given", () => {
    expect(updateVersionProblem("6.1.0", "5.0.0", "")).toBeNull();
    expect(updateVersionProblem("5.0.0", "5.0.0", "")).toMatch(/current release/);
    expect(updateVersionProblem("4.9", "5.0.0", "")).toMatch(/sorts before.*sequence number/);
    expect(updateVersionProblem("4.9", "5.0.0", "3")).toBeNull();
    // WP-78 (§19.27.4): no version is valid; the backend orders it after the current release.
    expect(updateVersionProblem("", "5.0.0", "")).toBeNull();
    expect(updateVersionProblem("0+20261221", "5.0.0", "")).toMatch(/reserved/);
    expect(seqProblem("", 1)).toBeNull();
    expect(seqProblem("1", 1)).toMatch(/above 1/);
    expect(seqProblem("x", 1)).toMatch(/whole/);
    expect(seqProblem("2", 1)).toBeNull();
  });
  it("names the stages of the update job", () => {
    expect(packStage("apply")).toBe("applying");
    expect(packStage("listing")).toBe("reading the listing");
    const j = { job: "update" as const, state: "running" as const, done: 0, total: 0, pack: "p", message: "hash" };
    expect(jobLabel(j)).toBe("Staging");
    expect(jobLabel({ ...j, message: "apply" })).toBe("Updating");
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

async function until(cond: () => boolean, what: string, ms = 1500): Promise<void> {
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

const $ = <T extends Element = HTMLElement>(sel: string): T | null => document.body.querySelector(sel) as T | null;
const byText = (sel: string, text: string) => [...document.body.querySelectorAll<HTMLElement>(sel)].find((b) => b.textContent?.includes(text));

function typeInto(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value);
  act(() => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function pick(el: HTMLSelectElement, value: string): void {
  Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(el, value);
  act(() => {
    el.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

const click = (el: Element | undefined | null) => act(() => (el as HTMLElement).click());

beforeEach(() => {
  useDialogs.setState({ addPack: null, addPackListing: false, packsOpen: false, update: null, cliOpen: false });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
});

async function withMock(opts: MockOptions = {}) {
  const mock = createMockBackend({ count: 50, ...opts });
  const stageUpdate = vi.fn(mock.stageUpdate);
  const applyUpdate = vi.fn(mock.applyUpdate);
  const discardUpdate = vi.fn(mock.discardUpdate);
  const addPackListing = vi.fn(mock.addPackListing);
  setBackend({ ...mock, stageUpdate, applyUpdate, discardUpdate, addPackListing });
  await mock.onEvent((e) => useApp.getState().onEvent(e));
  await useApp.getState().init();
  const pack = useApp.getState().state!.catalog!.packs[0];
  return { mock, pack, stageUpdate, applyUpdate, discardUpdate, addPackListing };
}

/** Open Update pack for `pack`, check `dir`, stage the suggested version; resolves at the report. */
async function stageTo(pack: string, dir: string): Promise<void> {
  act(() => useDialogs.getState().openUpdate(pack));
  await until(() => !!$("[data-testid=update-choose]"), "choose phase");
  typeInto($<HTMLInputElement>("#update-dir")!, dir);
  click(byText("button", "Check"));
  await until(() => !!$("[data-testid=update-preflight]"), "preflight");
  click($<HTMLButtonElement>("[data-testid=update-stage]"));
  await until(() => !!$("[data-testid=update-running]"), "staging phase");
  await until(() => !!$("[data-testid=update-report]"), "report", 6000);
}

describe("update pack dialog", () => {
  it("stages, shows the report, and applies with relink and the chain", async () => {
    const { pack, stageUpdate, applyUpdate } = await withMock();
    mount(<UpdatePackDialog />);
    act(() => useDialogs.getState().openUpdate(pack.pack));
    await until(() => !!$("[data-testid=update-choose]"), "choose phase");
    typeInto($<HTMLInputElement>("#update-dir")!, "D:\\ga\\Dungeon Kit v2.0");
    click(byText("button", "Check"));
    await until(() => !!$("[data-testid=update-preflight]"), "preflight");
    expect(document.body.textContent).toContain(`current release ${pack.release}`);
    expect($<HTMLInputElement>("[aria-label='New version']")!.value).toBe("2.0");
    // An older version needs a sequence number.
    typeInto($<HTMLInputElement>("[aria-label='New version']")!, "0.9");
    expect(document.body.textContent).toContain("sorts before the current release");
    expect($<HTMLButtonElement>("[data-testid=update-stage]")!.disabled).toBe(true);
    typeInto($<HTMLInputElement>("[aria-label='New version']")!, "2.0");
    click($<HTMLButtonElement>("[data-testid=update-stage]"));
    await until(() => !!$("[data-testid=update-running]"), "staging phase");
    expect(stageUpdate.mock.calls[0][0] as StageUpdateRequest).toMatchObject({ pack: pack.pack, dir: "D:\\ga\\Dungeon Kit v2.0", version: "2.0", seq: null, rescan: false });
    expect(document.body.textContent).toContain("The catalog does not change while staging");
    await until(() => !!$("[data-testid=update-report]"), "report", 6000);

    // The report: asset tiles, files, sub-packs, attention, impact; no gate here.
    const report = $("[data-testid=update-report]")!;
    expect(report.textContent).toContain(`${pack.release} → 2.0`);
    expect($("[data-testid=report-assets]")!.textContent).toContain("tombstoned");
    expect($("[data-testid=report-files]")!.textContent).toContain("Moved (same name)");
    expect(document.body.querySelectorAll("[data-testid=report-subpacks] tbody tr").length).toBe(4);
    expect($("[data-code=subpack_new]")).not.toBeNull();
    expect($("[data-testid=report-impact]")!.textContent).toContain("sample-godot-game");
    expect($("[data-blocking]")).toBeNull();
    expect($<HTMLInputElement>("[aria-label='Point the pack at the new folder']")!.checked).toBe(true);
    expect($<HTMLInputElement>("[aria-label='Then analyze, render thumbnails and classify']")!.checked).toBe(true);
    expect($<HTMLButtonElement>("[data-testid=update-apply]")!.disabled).toBe(false);
    click($<HTMLButtonElement>("[data-testid=update-apply]"));
    await until(() => !!$("[data-testid=update-running]"), "applying phase");
    expect(applyUpdate.mock.calls[0][0] as ApplyUpdateRequest).toEqual({ pack: pack.pack, version: "2.0", acceptTombstones: [], relink: true, chain: true });
    await until(() => !!$("[data-testid=update-done]"), "done", 6000);
    expect($("[data-testid=update-done]")!.textContent).toMatch(/applied .* 2\.0 .*folder set to D:\\ga\\Dungeon Kit v2\.0.*analyzed/);
    await until(() => useApp.getState().state!.catalog!.packs.find((p) => p.pack === pack.pack)!.release === "2.0", "release in app state");
  }, 20_000);

  it("keeps Apply disabled until each blocking sub-pack is accepted", async () => {
    const { pack, applyUpdate } = await withMock();
    mount(<UpdatePackDialog />);
    await stageTo(pack.pack, "D:\\ga\\Dungeon Kit 3.0 reorg");
    const gate = $("[data-blocking][data-code=tombstone_gate]")!;
    expect(gate).not.toBeNull();
    expect($("tr[data-gate]")).not.toBeNull();
    const apply = $<HTMLButtonElement>("[data-testid=update-apply]")!;
    expect(apply.disabled).toBe(true);
    expect(document.body.textContent).toContain("Accept the blocking sub-pack to apply");
    const box = gate.querySelector<HTMLInputElement>("input[type=checkbox]")!;
    click(box);
    expect(apply.disabled).toBe(false);
    click(box);
    expect(apply.disabled).toBe(true);
    click(box);
    // Relink off: the root stays.
    click($<HTMLInputElement>("[aria-label='Point the pack at the new folder']"));
    click($<HTMLInputElement>("[aria-label='Then analyze, render thumbnails and classify']"));
    click(apply);
    await until(() => !!$("[data-testid=update-done]"), "done", 6000);
    expect(applyUpdate.mock.calls[0][0]).toEqual({ pack: pack.pack, version: "3.0", acceptTombstones: [`${pack.pack}-props`], relink: false, chain: false });
  }, 20_000);

  it("discards a staged update and reopens a waiting one from the Packs view", async () => {
    const { pack, discardUpdate } = await withMock();
    mount(
      <>
        <PacksDialog />
        <UpdatePackDialog />
      </>,
    );
    await stageTo(pack.pack, "D:\\ga\\Dungeon Kit v1.1");
    // Close; the Packs view offers Review for the staged update.
    act(() => useDialogs.getState().closeUpdate());
    act(() => useDialogs.getState().openPacks());
    await until(() => !!$(`[data-testid=review-${pack.pack}]`), "review button");
    expect(document.body.textContent).toContain("→ 1.1 staged");
    click($(`[data-testid=review-${pack.pack}]`));
    await until(() => !!$("[data-testid=update-report]"), "report reopened");
    click($<HTMLButtonElement>("[data-testid=update-discard]"));
    await until(() => !!$("[data-testid=update-choose]"), "back to choose");
    expect(discardUpdate).toHaveBeenCalledWith(pack.pack, "1.1");
    expect(await backend().getStagedUpdate(pack.pack)).toBeNull();
  }, 20_000);

  it("chooses the pack when opened from the menu, and refuses a folder inside the catalog", async () => {
    const { pack } = await withMock();
    mount(<UpdatePackDialog />);
    act(() => useDialogs.getState().openUpdate());
    await until(() => !!$("#update-pack-select"), "pack select");
    expect($("[data-testid=update-choose]")).toBeNull();
    pick($<HTMLSelectElement>("#update-pack-select")!, pack.pack);
    await until(() => !!$("[data-testid=update-choose]"), "choose phase");
    typeInto($<HTMLInputElement>("#update-dir")!, "C:\\mock\\catalog\\packs");
    click(byText("button", "Check"));
    await until(() => !!$("[data-testid=update-preflight]"), "preflight");
    expect($("[data-note=inside_catalog]")).not.toBeNull();
    expect($<HTMLButtonElement>("[data-testid=update-stage]")!.disabled).toBe(true);
  });
});

describe("add from a listing", () => {
  it("shows format errors with their line, needs references, offers *.url, and starts the job", async () => {
    const { addPackListing } = await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack());
    click($("[data-testid=add-pack-listing-mode]"));
    await until(() => !!$("[data-testid=add-listing-dialog]"), "listing dialog");
    expect($<HTMLSelectElement>("#listing-format")!.value).toBe("okf");

    typeInto($<HTMLInputElement>("#listing-file")!, "C:\\okf\\bad-path-index.ndjson");
    click($("[data-testid=listing-check]"));
    await until(() => !!$("[data-testid=listing-preflight]"), "preflight");
    expect($("[data-note=listing_error]")!.textContent).toContain("Line 17:");
    expect($("[aria-label='Pack ID']")).toBeNull();
    expect($<HTMLButtonElement>("[data-testid=add-listing-submit]")!.disabled).toBe(true);

    typeInto($<HTMLInputElement>("#listing-file")!, "C:\\okf\\path-index.ndjson");
    click($("[data-testid=listing-check]"));
    await until(() => !!$("[aria-label='Pack ID']"), "form");
    expect($("[data-note=refs_needed]")).not.toBeNull();
    typeInto($<HTMLInputElement>("[aria-label='Pack ID']")!, "kaykit-complete");
    typeInto($<HTMLInputElement>("[aria-label='Version']")!, "5.0.0");
    expect($<HTMLButtonElement>("[data-testid=add-listing-submit]")!.disabled).toBe(true);
    click($("[aria-label='Allow missing references']"));
    expect($<HTMLButtonElement>("[data-testid=add-listing-submit]")!.disabled).toBe(false);
    click($("[aria-label='Allow missing references']"));

    typeInto($<HTMLInputElement>("#listing-refs")!, "D:\\ga\\KayKit v6.1");
    click($("[data-testid=listing-check]"));
    await until(() => !!$("[data-note=refs_unmatched]"), "refs checked");
    expect($("[data-note=refs_needed]")).toBeNull();
    expect($("[data-testid=listing-refs]")!.textContent).toContain("13,240 found at the same path");
    click(byText("button", "Ignore *.url"));
    await until(() => !$("[data-note=url_files]") && !!$("[aria-label='Ignore patterns']"), "url note gone");
    expect($<HTMLTextAreaElement>("[aria-label='Ignore patterns']")!.value).toBe("*.url");
    expect($<HTMLInputElement>("[aria-label='Pack ID']")!.value).toBe("kaykit-complete");
    expect($<HTMLButtonElement>("[data-testid=add-listing-submit]")!.disabled).toBe(false);
    click($<HTMLButtonElement>("[data-testid=add-listing-submit]"));
    await until(() => !useDialogs.getState().addPack, "dialog closes");
    expect(addPackListing.mock.calls[0][0] as AddListingRequest).toMatchObject({ listing: "C:\\okf\\path-index.ndjson", format: "okf", refsFrom: "D:\\ga\\KayKit v6.1", allowMissingRefs: false, pack: "kaykit-complete", version: "5.0.0", sha256: true, ignore: ["*.url"] });
    await until(() => useApp.getState().jobs.some((j) => j.job === "pack" && j.state === "running"), "pack job");
    await until(() => useApp.getState().jobs.some((j) => j.job === "pack" && j.state === "done"), "pack job done", 6000);
    const added = useApp.getState().state!.catalog!.packs.find((p) => p.pack === "kaykit-complete")!;
    expect(added.release).toBe("5.0.0");
    expect(added.available).toBe(false);
  }, 20_000);
});

describe("command line & MCP", () => {
  it("shows the CLI path and copies the MCP commands", async () => {
    await withMock();
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    mount(<CliDialog />);
    act(() => useDialogs.getState().openCli());
    await until(() => !!$("[data-testid=cli-info]"), "cli info");
    expect($("[data-testid=cli-path]")!.textContent).toContain("assetarium-cli.exe");
    click($("[data-testid=cli-mcp] button"));
    await until(() => writeText.mock.calls.length === 1, "copied");
    expect(writeText).toHaveBeenCalledWith('claude mcp add assetarium -- "C:\\Users\\me\\AppData\\Local\\Assetarium\\assetarium-cli.exe" mcp');
    expect(document.body.querySelectorAll("[data-testid=cli-mcp-import]").length).toBe(2);
    expect($("[data-testid=cli-mcp-import]")!.textContent).toContain('--allow-import "C:\\Projects\\sample-godot-game"');
  });

  it("says when the CLI is not built and how to build it", async () => {
    await withMock({ cliMissing: true });
    mount(<CliDialog />);
    act(() => useDialogs.getState().openCli());
    await until(() => !!$("[data-testid=cli-missing]"), "missing");
    expect($("[data-testid=cli-missing]")!.textContent).toContain("Not built");
    expect($("[data-testid=cli-build]")!.textContent).toContain("cargo build -p assetarium-cli");
    expect($("[data-testid=cli-mcp]")).toBeNull();
  });
});
