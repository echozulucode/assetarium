// WP-64 unit tests: tag editor edits -> tag_assets request, provisional marks, taxonomy pickers,
// import items, job summaries.
import { describe, expect, it } from "vitest";
import type { JobStatus, TagDto } from "../api/types";
import { jobSummary } from "../components/JobsMenu";
import { importItems, normalizeDest, projectName } from "./importPlan";
import { NO_EDITS, addTag, categoriesFor, categoryProvisional, hasEdits, kindParents, normalizeTag, removeTag, sourceLabel, tagRows, toRequest } from "./tagEdits";

const tag = (t: string, source: TagDto["source"], provisional = false, confidence?: number): TagDto => ({ tag: t, source, provisional, confidence });

describe("tag edits", () => {
  it("normalizes typed tags", () => {
    expect(normalizeTag("  Dark   Fantasy ")).toBe("dark-fantasy");
    expect(normalizeTag("x".repeat(80))).toHaveLength(64);
    expect(normalizeTag("   ")).toBe("");
  });

  it("add and remove undo each other and skip existing tags", () => {
    let e = addTag(NO_EDITS, "Shield", ["knight"]);
    expect(e.add).toEqual(["shield"]);
    expect(addTag(e, "shield", ["knight"])).toBe(e);
    expect(addTag(e, "knight", ["knight"])).toBe(e); // already effective
    e = removeTag(e, "shield");
    expect(e.add).toEqual([]);
    e = removeTag(e, "knight");
    expect(e.remove).toEqual(["knight"]);
    e = addTag(e, "knight", ["knight"]);
    expect(e.remove).toEqual([]);
    expect(hasEdits(e)).toBe(false);
  });

  it("builds the tag_assets request only when something changes", () => {
    expect(toRequest(["ast_1"], NO_EDITS)).toBeNull();
    expect(toRequest([], { ...NO_EDITS, add: ["x"] })).toBeNull();
    expect(toRequest(["ast_1", "ast_2"], { add: ["a"], remove: ["b"], category: "weapon", reviewed: true })).toEqual({ ids: ["ast_1", "ast_2"], add: ["a"], remove: ["b"], category: "weapon", reviewed: true });
    expect(toRequest(["ast_1"], { ...NO_EDITS, category: "prop" })).toEqual({ ids: ["ast_1"], category: "prop" });
  });

  it("merges tag rows per name; provisional only when every source is", () => {
    const rows = tagRows([tag("sword", "rules", true, 0.7), tag("sword", "llm", true, 0.8), tag("blade", "override"), tag("blade", "rules", true), tag("metal", "fact")]);
    expect(rows.map((r) => r.tag)).toEqual(["blade", "metal", "sword"]);
    const sword = rows[2];
    expect(sword.provisional).toBe(true);
    expect(sword.confidence).toBe(0.8);
    expect(sourceLabel(sword)).toBe("rules");
    expect(rows[0].provisional).toBe(false);
    expect(sourceLabel(rows[0])).toBe("you");
    expect(sourceLabel(tagRows([tag("x", "llm", true)])[0])).toBe("LLM");
  });

  it("infers a provisional category from the label's tag rows (contract §19.14)", () => {
    expect(categoryProvisional("weapon", [tag("sword", "rules", true, 0.7)])).toBe(true);
    expect(categoryProvisional("weapon", [tag("sword", "rules", false, 0.9)])).toBe(false);
    expect(categoryProvisional("weapon", [tag("sword", "rules", true), tag("mine", "override")])).toBe(false);
    expect(categoryProvisional("weapon", [tag("x", "fact")])).toBe(false);
    expect(categoryProvisional(null, [tag("sword", "rules", true)])).toBe(false);
    // un-accepted LLM label beats a weaker rules label (the staged ammo_crate case)
    expect(categoryProvisional("container", [tag("ammo", "rules", false, 0.5), tag("ammo", "llm", true, 0.82)])).toBe(true);
    // rules win a tie and when stronger
    expect(categoryProvisional("weapon", [tag("a", "rules", false, 0.8), tag("a", "llm", true, 0.8)])).toBe(false);
    expect(categoryProvisional("weapon", [tag("a", "rules", false, 0.9), tag("b", "llm", true, 0.7)])).toBe(false);
    // accepted LLM wins outright
    expect(categoryProvisional("prop", [tag("a", "rules", true, 0.9), tag("b", "llm", false, 0.6)])).toBe(false);
  });

  it("offers the categories that fit the kind or one of its parents", () => {
    const tax = {
      kinds: [
        { name: "model", parent: null },
        { name: "character", parent: "model" },
        { name: "sprite", parent: null },
      ],
      categories: [
        { name: "weapon", kinds: ["model"] },
        { name: "hero", kinds: ["character"] },
        { name: "tile", kinds: ["sprite"] },
        { name: "misc", kinds: [] },
      ],
    };
    expect(categoriesFor(tax, "character", kindParents(tax))).toEqual(["hero", "misc", "weapon"]);
    expect(categoriesFor(tax, "sprite", kindParents(tax))).toEqual(["misc", "tile"]);
    expect(categoriesFor({ categories: ["b", "a", "a"] }, "x")).toEqual(["a", "b"]);
    expect(categoriesFor(null, "x")).toEqual([]);
  });
});

describe("import plan", () => {
  it("normalizes the destination folder", () => {
    expect(normalizeDest("")).toBeNull();
    expect(normalizeDest("  ./assets\\\\chars\\ ")).toBe("assets/chars");
    expect(normalizeDest("/assets//x/")).toBe("assets/x");
  });
  it("gives one item per asset with the shared format and destination", () => {
    expect(importItems(["a", "b"], "glb", "res/models")).toEqual([
      { id: "a", format: "glb", dest: "res/models" },
      { id: "b", format: "glb", dest: "res/models" },
    ]);
    expect(importItems(["a"], null, " ")).toEqual([{ id: "a", format: null, dest: null }]);
  });
  it("names projects by their last folder", () => {
    expect(projectName("C:\\Projects\\my-game\\")).toBe("my-game");
    expect(projectName("/tmp/demo")).toBe("demo");
  });
});

describe("jobs", () => {
  const j = (p: Partial<JobStatus>): JobStatus => ({ job: "analyze", state: "idle", done: 0, total: 0, pack: null, message: null, ...p });
  it("summarizes each state", () => {
    expect(jobSummary(undefined)).toBe("not run yet");
    expect(jobSummary(j({ state: "running", done: 1200, total: 4000, pack: "kaykit" }))).toBe("running 1,200 / 4,000 · kaykit");
    expect(jobSummary(j({ state: "done", message: "12 analyzed, 0 failed" }))).toBe("12 analyzed, 0 failed");
    expect(jobSummary(j({ state: "failed", message: "io error" }))).toBe("io error");
    expect(jobSummary(j({ state: "canceled" }))).toBe("canceled");
  });
});
