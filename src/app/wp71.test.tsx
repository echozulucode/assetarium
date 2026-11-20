// WP-71U unit tests (contract v5 §19.24.2, §19.24.3): the rig block in the detail panel (fixture
// and mock), the related list's rig mode, the clip picker's "missing on model" labels, the license
// pre-fill in Add pack, Add from listing and Update (ambiguous → nothing; nothing is sent until
// Add/Apply), Packs → Edit… (setPackLicense, the staged-update warning), and the mock data.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import detailJson from "../api/fixtures/AssetDetail.json";
import { createMockBackend } from "../api/mock";
import { generateCatalog } from "../api/mocklib/generate";
import { mockDetect } from "../api/mocklib/license";
import { mockRelation, mockRigOf, RIG_FULL, RIG_MEDIUM } from "../api/mocklib/rig";
import type { AddPackRequest, AssetDetail, AssetView, ClipSource, LicenseDetection, PackFile, RelatedResponse, RigSummary, SetLicenseRequest } from "../api/types";
import { AddPackDialog } from "../components/AddPackDialog";
import { DetailPanel, factEntries, factText, RigBlock } from "../components/DetailPanel";
import { DetectedNote, licenseFileProblem, licenseIdProblem, licensePrefill, resultWarnings } from "../components/PackLicenseDialog";
import { PacksDialog } from "../components/PacksDialog";
import { RelatedList } from "../components/RelatedList";
import { UpdatePackDialog } from "../components/UpdatePackDialog";
import { buildClipChoices, clipOptionLabel, missingOnModelText } from "../viewers/model/clips";
import { ModelViewer } from "../viewers/model/ModelViewer";
import { useApp } from "../stores/appStore";
import { useDetail } from "../stores/detailStore";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { setBackend } from "./backendRef";
import { useDialogs } from "./dialogs";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
// jsdom has neither ResizeObserver nor WebGL; the model viewer reports the latter and still renders.
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

// ---- harness (as wp69.test.tsx) --------------------------------------------------------------------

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

const $ = <T extends Element = HTMLElement>(sel: string): T | null => document.body.querySelector(sel) as T | null;
const $$ = (sel: string) => [...document.body.querySelectorAll<HTMLElement>(sel)];
const byText = (sel: string, text: string) => $$(sel).find((b) => b.textContent?.includes(text));
const click = (el: Element | undefined | null) => act(() => (el as HTMLElement).click());

function typeInto(el: HTMLInputElement, value: string): void {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, value);
  act(() => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

beforeEach(() => {
  useDialogs.setState({ addPack: null, addPackListing: false, packsOpen: false, update: null, cliOpen: false });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const COUNT = 400;

async function withMock() {
  const mock = createMockBackend({ count: COUNT });
  const spies = {
    addPack: vi.fn(mock.addPack),
    setPackLicense: vi.fn(mock.setPackLicense),
    applyUpdate: vi.fn(mock.applyUpdate),
    addPackListing: vi.fn(mock.addPackListing),
  };
  setBackend({ ...mock, ...spies });
  await mock.onEvent((e) => useApp.getState().onEvent(e));
  await useApp.getState().init();
  return { mock, ...spies };
}

/** A mock asset with the 21-joint rig (the brief's Mannequin_Medium case). */
function mediumAsset() {
  const a = generateCatalog(COUNT).assets.find((x) => x.active && mockRigOf(x) === RIG_MEDIUM);
  if (!a) throw new Error("no medium-rig asset in the mock catalog");
  return a;
}

// The lead's frozen fixture (written by the core DTO test): the KayKit-like Mannequin_Medium.
const detailFixtures = detailJson as unknown as AssetDetail[];
const mannequin = detailFixtures.find((d) => d.name === "Mannequin_Medium")!;

// ---- rig block --------------------------------------------------------------------------------------

describe("rig block (§19.24.2)", () => {
  it("renders the fixture's exact and compatible matches with the missing joints on each side", () => {
    mount(<RigBlock rig={mannequin.rig!} />);
    const block = $("[data-testid=rig-block]")!;
    expect(block.dataset.rig).toBe("rig:5c1e07b2");
    expect(block.textContent).toContain("21 joints");
    const rows = $$("[data-relation]");
    expect(rows.map((r) => r.dataset.relation)).toEqual(["exact", "compatible"]);
    const compat = $("[data-relation=compatible]")!;
    expect(compat.dataset.signature).toBe("rig:aa3d41f0");
    expect(compat.textContent).toContain("23 joints");
    expect(compat.textContent).toContain("99 assets · 97 animations");
    expect(compat.querySelector("[data-testid=missing-here]")!.textContent).toBe("Missing on this asset: handslot.l, handslot.r (their tracks are dropped)");
    expect(compat.querySelector("[data-testid=missing-there]")!.textContent).toBe("Missing on that rig: none");
    // An exact match has no missing joints to list.
    expect($("[data-relation=exact] [data-testid=missing-here]")).toBeNull();
  });

  it("lists joints missing on the other side, marks a cut list, and clips untrusted names", () => {
    const long = "x".repeat(400);
    const rig: RigSummary = {
      signature: "rig:aa3d41f07c2e9b15",
      joints: 23,
      complete: false,
      matchesTruncated: true,
      matches: [{ signature: "rig:5c1e07b2d94a6f38", relation: "compatible", joints: 21, assets: 1, animations: 0, missingHere: [], missingThere: ["handslot.l", long], missingTruncated: true }],
    };
    mount(<RigBlock rig={rig} />);
    const there = $("[data-testid=missing-there]")!.textContent!;
    expect(there).toMatch(/^Missing on that rig: handslot\.l, x+…, … \(they stay in bind pose\)$/);
    expect(there.length).toBeLessThan(200);
    expect($("[data-testid=missing-here]")!.textContent).toBe("Missing on this asset: none");
    expect($("[data-testid=rig-block]")!.textContent).toContain("joint list is incomplete");
    expect($("[data-testid=rig-block]")!.textContent).toContain("Only the first 1 matches are shown.");
    expect($("[data-relation=compatible]")!.textContent).toContain("1 asset · 0 animations");
  });

  it("shows the mock's Mannequin-like case in the detail panel: compatible with rig:aa3d…, missing handslot.l and handslot.r", async () => {
    await withMock();
    const a = mediumAsset();
    useUi.setState({ detailOpen: true });
    useSelection.setState({ selected: new Set([a.id]), primary: a.id });
    // jsdom has no WebGL: the model viewer reports that and the panel still renders.
    vi.spyOn(console, "error").mockImplementation(() => {});
    mount(<DetailPanel />);
    await until(() => !!$("[data-testid=rig-block]"), "rig block");
    expect($("[data-testid=rig-block]")!.dataset.rig).toBe(RIG_MEDIUM.signature);
    const compat = $("[data-testid=rig-block] [data-relation=compatible]")!;
    expect(compat.dataset.signature).toBe(RIG_FULL.signature);
    expect(compat.querySelector("[data-testid=missing-here]")!.textContent).toContain("handslot.l, handslot.r");
    expect($("[data-testid=rig-block] [data-relation=exact]")!.dataset.signature).toBe(RIG_MEDIUM.signature);
    act(() => useSelection.getState().reset());
    act(() => useDetail.getState().reset());
  });
});

// ---- related list, rig mode --------------------------------------------------------------------------

describe("related list, rig mode", () => {
  it("labels each row exact or compatible and names the missing joints", async () => {
    const { mock } = await withMock();
    const a = mediumAsset();
    const related = await mock.listRelated(a.id, "rig", 200);
    // Backend order: exact first, then compatible.
    const rels = related.related.map((r) => r.rig!.relation);
    expect(rels.indexOf("compatible")).toBeGreaterThan(rels.lastIndexOf("exact"));
    useDetail.setState({ related: { ...related, related: related.related.slice(0, 2).concat(related.related.filter((r) => r.rig?.relation === "compatible").slice(0, 2)) } as RelatedResponse, relatedMode: "rig", relatedLoading: false });
    mount(<RelatedList />);
    expect($$("li [data-relation=exact]").length).toBe(2);
    expect($$("li [data-relation=compatible]").length).toBe(2);
    expect($$("[data-testid=related-missing]").map((e) => e.textContent)).toEqual(["missing here: handslot.l, handslot.r", "missing here: handslot.l, handslot.r"]);
    expect(related.related.find((r) => r.rig?.relation === "compatible")!.why).toBe("rig compatible: missing here handslot.l, handslot.r");
    act(() => useDetail.getState().reset());
  });
});

// ---- clip picker --------------------------------------------------------------------------------------

const pf = (rel: string): PackFile => ({ rel, packPath: `p/${rel}`, size: 1 });
const src = (name: string, relation: ClipSource["relation"], missingOnModel: string[] = []): ClipSource => ({ assetId: `ast_${name}`, name, format: "glb", main: pf(`${name}.glb`), files: [pf(`${name}.glb`)], clips: ["Run", "Idle"], relation, missingOnModel });

describe("clip picker", () => {
  it('labels compatible clips "missing on model: …" and lists exact sources first', () => {
    const choices = buildClipChoices(["Wave"], [src("Rig_Medium_Run", "compatible", ["handslot.l", "handslot.r"]), src("Mannequin_Medium_B", "exact")]);
    expect(choices.map(clipOptionLabel)).toEqual([
      "Wave",
      "Run (Mannequin_Medium_B)",
      "Idle (Mannequin_Medium_B)",
      "Run (Rig_Medium_Run) — missing on model: handslot.l, handslot.r",
      "Idle (Rig_Medium_Run) — missing on model: handslot.l, handslot.r",
    ]);
    // The key still points at the backend's source index.
    expect(choices[3]).toMatchObject({ key: "src:0:Run", sourceIndex: 0, relation: "compatible" });
    expect(missingOnModelText(["a", "b", "c", "d", "e", "f"])).toBe("missing on model: a, b, c, d +2 more");
  });

  it("puts compatible clips in their own group of the viewer's picker", async () => {
    const view = { detail: { id: "ast_X" }, viewer: { kind: "model", format: "glb", main: pf("m.glb"), files: [pf("m.glb")], rig: "rig:5c1e07b2", clips: [], problem: null } } as unknown as AssetView;
    const mock = createMockBackend({ count: 10 });
    setBackend({ ...mock, compatibleClips: async () => [src("Rig_Medium_Run", "compatible", ["handslot.l", "handslot.r"]), src("Mannequin_B", "exact")] });
    mount(<ModelViewer view={view} />);
    await until(() => !!$("select[aria-label='Animation clip'] optgroup[label='Compatible rig']"), "clip picker");
    expect([...$("optgroup[label='Same rig']")!.querySelectorAll("option")].map((o) => o.textContent)).toEqual(["Run (Mannequin_B)", "Idle (Mannequin_B)"]);
    expect([...$("optgroup[label='Compatible rig']")!.querySelectorAll("option")].map((o) => o.textContent)).toEqual(["Run (Rig_Medium_Run) — missing on model: handslot.l, handslot.r", "Idle (Rig_Medium_Run) — missing on model: handslot.l, handslot.r"]);
  });

  it("gets both relations from the mock's compatible_clips", async () => {
    const { mock } = await withMock();
    const clips = await mock.compatibleClips(mediumAsset().id);
    expect(clips.map((c) => c.relation)).toEqual(["exact", "exact", "compatible", "compatible"]);
    expect(clips[2].missingOnModel).toEqual(["handslot.l", "handslot.r"]);
    expect(clips[0].missingOnModel).toEqual([]);
  });
});

// ---- license pre-fill ---------------------------------------------------------------------------------

const KAYKIT = "C:\\ga\\The Complete KayKit Collection v6.1";
const MIXED = "C:\\ga\\Mixed License Pack 1.0";

describe("license pre-fill rules", () => {
  it("uses only the backend's overall suggestion; ambiguous or none fills nothing", () => {
    expect(licensePrefill(mockDetect(KAYKIT))).toEqual({ id: "CC0-1.0", file: "License.txt" });
    expect(licensePrefill(mockDetect(MIXED))).toBeNull();
    expect(licensePrefill(null)).toBeNull();
    // Per-file suggestions without an overall one are not turned into a pre-fill (no TS guessing).
    const perFileOnly: LicenseDetection = { candidates: [{ path: "LICENSE", bytes: 10, kind: "license", suggested: "MIT" }], ambiguous: false, complete: true };
    expect(licensePrefill(perFileOnly)).toBeNull();
    expect(licensePrefill({ ...perFileOnly, suggested: "MIT", ambiguous: true })).toBeNull();
  });
  it("checks ids and files as set_pack_license does", () => {
    expect(licenseIdProblem("CC0-1.0")).toBeNull();
    expect(licenseIdProblem("LicenseRef-LimeZu")).toBeNull();
    expect(licenseIdProblem("MIT OR Apache-2.0")).toMatch(/one SPDX/);
    expect(licenseIdProblem("")).toMatch(/Enter/);
    expect(licenseFileProblem("")).toBeNull();
    expect(licenseFileProblem("Docs/License.txt")).toBeNull();
    expect(licenseFileProblem("C:\\x\\License.txt")).toMatch(/inside the pack/);
    expect(licenseFileProblem("../License.txt")).toMatch(/\.\./);
  });
  it("shows the note only while the fields hold the suggestion", () => {
    mount(<DetectedNote prefill={{ id: "CC0-1.0", file: "License.txt" }} id="CC0-1.0" file="License.txt" />);
    expect($("[data-testid=license-detected]")!.textContent).toMatch(/^Detected from License\.txt — check\./);
    act(() => root!.render(<DetectedNote prefill={{ id: "CC0-1.0", file: "License.txt" }} id="MIT" file="License.txt" />));
    expect($("[data-testid=license-detected]")).toBeNull();
  });
});

describe("add pack: detected license", () => {
  it("pre-fills id and file with the note, sends nothing until Add, then sends both", async () => {
    const { addPack, setPackLicense } = await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack(KAYKIT));
    await until(() => !!$("[data-testid=preflight]") && !!$("[aria-label='License']"), "preflight");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("CC0-1.0");
    expect($<HTMLInputElement>("[aria-label='License file']")!.value).toBe("License.txt");
    expect($("[data-testid=license-detected]")!.textContent).toContain("Detected from License.txt — check");
    expect($("[data-license-file='License.txt']")!.textContent).toContain("looks like CC0-1.0");
    expect(addPack).not.toHaveBeenCalled();
    expect(setPackLicense).not.toHaveBeenCalled();
    typeInto($<HTMLInputElement>("[aria-label='Pack ID']")!, "kaykit-complete");
    click($("[data-testid=add-pack-submit]"));
    await until(() => addPack.mock.calls.length === 1, "addPack");
    expect(addPack.mock.calls[0][0] as AddPackRequest).toMatchObject({ pack: "kaykit-complete", license: "CC0-1.0", licenseFile: "License.txt" });
    expect(setPackLicense).not.toHaveBeenCalled();
  });

  it("an ambiguous detection pre-fills nothing and says why", async () => {
    const { addPack } = await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack(MIXED));
    await until(() => !!$("[aria-label='License']"), "preflight");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("");
    expect($<HTMLInputElement>("[aria-label='License file']")!.value).toBe("");
    expect($("[data-testid=license-detected]")).toBeNull();
    expect($("[data-testid=license-ambiguous]")!.textContent).toMatch(/disagree, so nothing was filled in/);
    expect($$("[data-license-file]")).toHaveLength(2);
    // "Use file" fills the file only; the id stays the user's to type.
    click(byText("[data-license-file='LICENSE-CC0.txt'] button", "Use file"));
    expect($<HTMLInputElement>("[aria-label='License file']")!.value).toBe("LICENSE-CC0.txt");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("");
    expect(byText("div", "Enter the license to record its file.")).toBeTruthy();
    expect(($("[data-testid=add-pack-submit]") as HTMLButtonElement).disabled).toBe(true);
    expect(addPack).not.toHaveBeenCalled();
  });

  it("an edited id drops the note; a folder without a license file shows that", async () => {
    await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPack(KAYKIT));
    await until(() => !!$("[data-testid=license-detected]"), "note");
    typeInto($<HTMLInputElement>("[aria-label='License']")!, "CC-BY-4.0");
    expect($("[data-testid=license-detected]")).toBeNull();
    typeInto($<HTMLInputElement>("#add-pack-dir")!, "C:\\ga\\Plain Props 2.0");
    click(byText("button", "Check"));
    await until(() => $<HTMLInputElement>("[aria-label='Pack ID']")?.value === "plain-props", "second preflight");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("");
    expect($("[data-testid=add-pack-license]")).toBeNull();
  });
});

describe("add from listing: license files by name", () => {
  it("lists the named files and fills in nothing (a listing never suggests)", async () => {
    const { addPackListing, setPackLicense } = await withMock();
    mount(<AddPackDialog />);
    act(() => useDialogs.getState().openAddPackListing());
    await until(() => !!$("#listing-file"), "listing form");
    typeInto($<HTMLInputElement>("#listing-file")!, "C:\\okf\\path-index.ndjson");
    typeInto($<HTMLInputElement>("#listing-refs")!, KAYKIT);
    click($("[data-testid=listing-check]"));
    await until(() => !!$("[data-testid=listing-license]"), "listing license");
    expect($("[data-testid=listing-license]")!.textContent).toContain("License files named in the listing (1):");
    expect($("[data-license-file='License.txt']")!.textContent).not.toContain("looks like");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("");
    expect($("[data-testid=license-detected]")).toBeNull();
    expect(addPackListing).not.toHaveBeenCalled();
    expect(setPackLicense).not.toHaveBeenCalled();
  });
});

describe("update pack: detected license", () => {
  it("pre-fills, sends nothing while staging or before Apply, and records it after the apply", async () => {
    const { setPackLicense, applyUpdate } = await withMock();
    const pack = useApp.getState().state!.catalog!.packs.find((p) => p.license === "CC-BY-4.0")!;
    mount(<UpdatePackDialog />);
    act(() => useDialogs.getState().openUpdate(pack.pack));
    await until(() => !!$("#update-dir"), "choose");
    typeInto($<HTMLInputElement>("#update-dir")!, "D:\\ga\\KayKit Characters 2.0");
    click(byText("button", "Check"));
    await until(() => !!$("[data-testid=update-license]"), "license section");
    expect($("[data-note=license_changed]")!.textContent).toContain("looks like CC0-1.0; the pack records CC-BY-4.0");
    expect($<HTMLInputElement>("[data-testid=update-license] [aria-label='License']")!.value).toBe("CC0-1.0");
    expect($<HTMLInputElement>("[data-testid=update-license] [aria-label='License file']")!.value).toBe("License.txt");
    expect($("[data-testid=update-license] [data-testid=license-detected]")!.textContent).toContain("Detected from License.txt — check");
    click($("[data-testid=update-stage]"));
    await until(() => !!$("[data-testid=update-report]"), "report", 8000);
    expect(setPackLicense).not.toHaveBeenCalled();
    expect($("[data-testid=update-report-license]")!.textContent).toContain("Record the license CC0-1.0 (file License.txt) once the release is applied");
    expect($<HTMLInputElement>("[aria-label='Record the license']")!.checked).toBe(true);
    click($("[data-testid=update-apply]"));
    await until(() => applyUpdate.mock.calls.length === 1, "apply");
    expect(setPackLicense).not.toHaveBeenCalled();
    await until(() => !!$("[data-testid=update-license-result]"), "license recorded", 10000);
    expect(setPackLicense.mock.calls[0][0] as SetLicenseRequest).toEqual({ pack: pack.pack, license: { id: "CC0-1.0", file: "License.txt" } });
    expect($("[data-testid=update-license-result]")!.textContent).toContain("License CC0-1.0 recorded (file License.txt)");
    await until(() => useApp.getState().state!.catalog!.packs.find((p) => p.pack === pack.pack)!.license === "CC0-1.0", "catalog refreshed");
  }, 20000);

  it("an unchecked license in the report is not recorded; an ambiguous folder fills nothing", async () => {
    const { setPackLicense } = await withMock();
    const pack = useApp.getState().state!.catalog!.packs[0];
    mount(<UpdatePackDialog />);
    act(() => useDialogs.getState().openUpdate(pack.pack));
    await until(() => !!$("#update-dir"), "choose");
    typeInto($<HTMLInputElement>("#update-dir")!, "D:\\ga\\Mixed License Pack 2.0");
    click(byText("button", "Check"));
    await until(() => !!$("[data-testid=update-license]"), "license section");
    expect($<HTMLInputElement>("[data-testid=update-license] [aria-label='License']")!.value).toBe("");
    expect($("[data-testid=license-ambiguous]")).toBeTruthy();
    typeInto($<HTMLInputElement>("#update-dir")!, "D:\\ga\\Kenney Pack 2.0 cc-by");
    click(byText("button", "Check"));
    await until(() => $<HTMLInputElement>("[data-testid=update-license] [aria-label='License']")?.value === "CC0-1.0", "kenney preflight");
    click($("[data-testid=update-stage]"));
    await until(() => !!$("[data-testid=update-report]"), "report", 8000);
    act(() => $<HTMLInputElement>("[aria-label='Record the license']")!.click());
    click($("[data-testid=update-apply]"));
    await until(() => !!$("[data-testid=update-done]"), "done", 10000);
    await act(async () => new Promise((r) => setTimeout(r, 50)));
    expect(setPackLicense).not.toHaveBeenCalled();
    expect($("[data-testid=update-license-result]")).toBeNull();
  }, 20000);
});

// ---- Packs → Edit… --------------------------------------------------------------------------------------

describe("packs → edit license", () => {
  it("shows the recorded license and the detection, and saves through setPackLicense", async () => {
    const { setPackLicense } = await withMock();
    const pack = useApp.getState().state!.catalog!.packs[0];
    mount(<PacksDialog />);
    act(() => useDialogs.getState().openPacks());
    await until(() => !!$(`[data-testid=edit-${pack.pack}]`), "packs list");
    expect($(`[data-testid=license-of-${pack.pack}]`)!.textContent).toBe(pack.license);
    click($(`[data-testid=edit-${pack.pack}]`));
    await until(() => !!$("[data-testid=license-edit]"), "edit dialog");
    expect($("[data-testid=packs-dialog]")).toBeNull();
    expect($("[data-testid=license-current]")!.textContent).toContain(pack.license!);
    expect($("[data-testid=license-files]")!.textContent).toContain("License.txt");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe(pack.license);
    // Unchanged: nothing to save.
    expect(($("[data-testid=license-save]") as HTMLButtonElement).disabled).toBe(true);
    typeInto($<HTMLInputElement>("[aria-label='License file']")!, "License.txt");
    expect(setPackLicense).not.toHaveBeenCalled();
    click($("[data-testid=license-save]"));
    await until(() => !!$("[data-testid=license-result]"), "result");
    expect(setPackLicense.mock.calls[0][0]).toEqual({ pack: pack.pack, license: { id: pack.license, file: "License.txt" } });
    expect($("[data-testid=license-result]")!.textContent).toContain("License saved.");
    // The backend's own warning says it (no second line from the UI).
    expect($("[data-testid=license-warnings]")!.textContent!.trim()).toBe(`the catalog has an uncommitted change (packs/${pack.pack}/pack.yaml); commit it with git`);
    expect($("[data-testid=license-staged]")).toBeNull();
    click($("[data-testid=license-done]"));
    await until(() => !!$("[data-testid=packs-dialog]"), "back to packs");
  });

  it('shows the staged-update warning ("stage again") after a change', async () => {
    const { mock, setPackLicense } = await withMock();
    const pack = useApp.getState().state!.catalog!.packs[0];
    await mock.stageUpdate({ pack: pack.pack, dir: "D:\\ga\\Dungeon Kit v2.0", version: "2.0.0" });
    await until(() => useApp.getState().jobs.find((j) => j.job === "update")?.state === "done", "staged", 8000);
    mount(<PacksDialog />);
    act(() => useDialogs.getState().openPacks());
    await until(() => !!$(`[data-testid=edit-${pack.pack}]`), "packs list");
    click($(`[data-testid=edit-${pack.pack}]`));
    await until(() => !!$("[aria-label='License']"), "edit dialog");
    typeInto($<HTMLInputElement>("[aria-label='License']")!, "CC-BY-4.0");
    click($("[data-testid=license-save]"));
    await until(() => !!$("[data-testid=license-result]"), "result");
    expect(setPackLicense).toHaveBeenCalledTimes(1);
    expect($("[data-testid=license-staged]")!.textContent).toContain("The staged update 2.0.0 of " + pack.pack + " was built with the old pack.yaml: stage again before applying.");
    // The backend's staged-update warning is the alert above; the uncommitted one stays.
    expect($("[data-testid=license-warnings]")!.textContent!.trim()).toBe(`the catalog has an uncommitted change (packs/${pack.pack}/pack.yaml); commit it with git`);
    click($("[data-testid=license-stage-again]"));
    expect(useDialogs.getState().update).toEqual({ pack: pack.pack, dir: "" });
  }, 15000);

  it("pre-fills from the detection when nothing is recorded, and clears after a confirmation", async () => {
    const { mock, setPackLicense } = await withMock();
    const pack = useApp.getState().state!.catalog!.packs[1];
    await mock.setPackLicense({ pack: pack.pack });
    setPackLicense.mockClear();
    // The pack's folder name has no case of its own, so the mock finds nothing: no pre-fill.
    mount(<PacksDialog />);
    act(() => useDialogs.getState().openPacks());
    await until(() => $(`[data-testid=license-of-${pack.pack}]`)?.textContent === "no license", "no license shown");
    click($(`[data-testid=edit-${pack.pack}]`));
    await until(() => !!$("[data-testid=license-edit]"), "edit dialog");
    expect($("[data-testid=license-current]")!.textContent).toContain("No license recorded");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("");
    expect($("[data-testid=license-clear]")).toBeNull();
    act(() => root!.unmount());
    root = null;
    document.body.innerHTML = "";

    // A KayKit-named folder: pre-filled with the note; Save confirms.
    await mock.locatePack(pack.pack, KAYKIT);
    mount(<PacksDialog />);
    act(() => useDialogs.getState().openPacks());
    await until(() => !!$(`[data-testid=edit-${pack.pack}]`), "packs list");
    click($(`[data-testid=edit-${pack.pack}]`));
    await until(() => !!$("[data-testid=license-detected]"), "pre-fill note");
    expect($<HTMLInputElement>("[aria-label='License']")!.value).toBe("CC0-1.0");
    expect($<HTMLInputElement>("[aria-label='License file']")!.value).toBe("License.txt");
    expect(setPackLicense).not.toHaveBeenCalled();
    click($("[data-testid=license-save]"));
    await until(() => !!$("[data-testid=license-result]"), "saved");
    click($("[data-testid=license-done]"));
    await until(() => !!$(`[data-testid=edit-${pack.pack}]`), "packs list again");
    await until(() => $(`[data-testid=license-of-${pack.pack}]`)?.textContent === "CC0-1.0", "list refreshed");

    // Clear needs a second click.
    click($(`[data-testid=edit-${pack.pack}]`));
    await until(() => !!$("[data-testid=license-clear]"), "clear button");
    click($("[data-testid=license-clear]"));
    expect(setPackLicense).toHaveBeenCalledTimes(1);
    click($("[data-testid=license-clear-confirm]"));
    await until(() => !!$("[data-testid=license-result]"), "cleared");
    expect(setPackLicense.mock.calls[1][0]).toEqual({ pack: pack.pack });
    expect($("[data-testid=license-result]")!.textContent).toContain("License cleared.");
  }, 15000);
});

// ---- mock data --------------------------------------------------------------------------------------------

describe("mock rig and license data", () => {
  it("follows §19.24.2: subset rule, the size floor, and the KayKit-like case", async () => {
    expect(mockRelation(RIG_MEDIUM, RIG_FULL)).toEqual({ relation: "compatible", missingHere: ["handslot.l", "handslot.r"], missingThere: [] });
    expect(mockRelation(RIG_FULL, RIG_MEDIUM)).toEqual({ relation: "compatible", missingHere: [], missingThere: ["handslot.l", "handslot.r"] });
    expect(mockRelation(RIG_FULL, RIG_FULL)!.relation).toBe("exact");
    // A one-bone rig is a subset of everything but too small to match.
    expect(mockRelation({ signature: "rig:root", joints: ["hips"] }, RIG_FULL)).toBeNull();
    // Neither a subset nor a superset.
    expect(mockRelation({ signature: "rig:other", joints: [...RIG_MEDIUM.joints.slice(1), "tail"] }, RIG_MEDIUM)).toBeNull();
    expect(RIG_MEDIUM.joints).toHaveLength(21);
    expect(RIG_FULL.joints).toHaveLength(23);

    const { mock } = await withMock();
    const view = await mock.getAssetView(mediumAsset().id);
    const rig = view.detail.rig!;
    expect(rig).toMatchObject({ signature: RIG_MEDIUM.signature, joints: 21, complete: true, matchesTruncated: false });
    expect(rig.matches.map((m) => m.relation)).toEqual(["exact", "compatible"]);
    expect(rig.matches[1]).toMatchObject({ signature: RIG_FULL.signature, joints: 23, missingHere: ["handslot.l", "handslot.r"], missingThere: [] });
    expect(rig.matches[1].animations).toBeGreaterThan(0);
    expect(view.viewer.rig).toBe(RIG_MEDIUM.signature);
    // An unrigged asset has no rig.
    const plain = generateCatalog(COUNT).assets.find((x) => !x.rigged)!;
    expect((await mock.getAssetView(plain.id)).detail.rig).toBeUndefined();
  });

  it("returns realistic detections, reports and set results", async () => {
    const { mock } = await withMock();
    const kk = await mock.preflightPack(KAYKIT);
    expect(kk.license).toMatchObject({ suggested: "CC0-1.0", suggestedFile: "License.txt", ambiguous: false });
    expect((await mock.preflightPack(MIXED)).license).toMatchObject({ ambiguous: true });
    expect((await mock.preflightPack(MIXED)).license!.suggested).toBeUndefined();
    const lz = (await mock.preflightPack("C:\\ga\\LimeZu Modern Interiors")).license!;
    expect(lz.suggested).toBeUndefined();
    expect(lz.candidates.map((c) => c.kind)).toEqual(["pdf", "readme"]);
    const pack = useApp.getState().state!.catalog!.packs[0];
    const rep = await mock.getPackLicense(pack.pack);
    expect(rep.current).toEqual({ id: pack.license, commitToRepo: pack.commitToRepo ? "allowed" : "forbidden" });
    expect(rep.detection!.suggested).toBe(pack.license);
    await expect(mock.setPackLicense({ pack: pack.pack, license: { id: "MIT OR X" } })).rejects.toMatchObject({ kind: "invalid" });
    await expect(mock.setPackLicense({ pack: "nope", license: { id: "MIT" } })).rejects.toMatchObject({ kind: "not_found" });
    const same = await mock.setPackLicense({ pack: pack.pack, license: { id: pack.license! } });
    expect(same.changed).toBe(false);
    const r = await mock.setPackLicense({ pack: pack.pack, license: { id: "LicenseRef-Custom", file: "Docs/EULA.txt", commitToRepo: "forbidden" } });
    expect(r).toMatchObject({ changed: true, after: { id: "LicenseRef-Custom", file: "Docs/EULA.txt", commitToRepo: "forbidden" }, stagedUpdates: [] });
    expect((await mock.getPackLicense(pack.pack)).current!.file).toBe("Docs/EULA.txt");
    // A pack whose folder is missing has no detection.
    const gone = (await mock.listPacks()).find((p) => p.rootStatus === "missing")!;
    expect((await mock.getPackLicense(gone.pack)).detection).toBeUndefined();
  });
});

// ---- found against the real backend (bridge run) --------------------------------------------------

describe("real backend shapes", () => {
  it("shows the analyzer facts inside the cache envelope {facts, index}", () => {
    const real = { facts: { bounds: [[-0.3, 0, -0.2], [0.3, 1.6, 0.2]], clips: [], joints: ["root", "hips"], triangles: 12, vertexColours: false, warnings: [] }, index: { rig: "rig:27deef3a56a7da36", triangles: 12 } };
    const e = factEntries(real);
    expect(e.map(([k]) => k)).toEqual(["bounds", "joints", "triangles", "vertexColours"]);
    expect(e.map(([k, v]) => factText(k, v))).toEqual(["0.6 × 1.6 × 0.4", "2: root, hips", "12", "no"]);
    // The mock's flat facts still work.
    expect(factEntries({ triangles: 400, alpha: true }).map(([k]) => k)).toEqual(["triangles", "alpha"]);
  });
  it("drops the backend's staged-update warning only when the alert shows it", () => {
    const warnings = ["the catalog has an uncommitted change (packs/rigs/pack.yaml); commit it with git", "staged update(s) 2.0 of pack rigs were staged with the old pack.yaml; stage again before applying"];
    const r = { pack: "rigs", changed: true, stagedUpdates: ["2.0"], warnings };
    expect(resultWarnings(r)).toEqual([warnings[0]]);
    expect(resultWarnings({ ...r, stagedUpdates: [] })).toEqual(warnings);
  });
});
