import { describe, expect, it } from "vitest";
import type { FilterSpec } from "../api/types";
import { activeChips, canonGroup, hasFilters, isActive, removeChip, toggleFilter } from "./filters";

describe("facet filters", () => {
  it("array groups toggle values (OR within a group)", () => {
    let f = toggleFilter({}, "pack", "dungeon-kit");
    f = toggleFilter(f, "pack", "forest-pack");
    expect(f.packs).toEqual(["dungeon-kit", "forest-pack"]);
    expect(isActive(f, "pack", "forest-pack")).toBe(true);
    f = toggleFilter(f, "pack", "dungeon-kit");
    f = toggleFilter(f, "pack", "forest-pack");
    expect(f.packs).toBeUndefined();
    expect(hasFilters(f)).toBe(false);
  });

  it("tags, formats, kinds, categories, licenses map to their FilterSpec fields", () => {
    let f = {};
    for (const [g, v] of [["tag", "wood"], ["format", "glb"], ["kind", "image"], ["category", "prop"], ["license", "CC0-1.0"]] as const) f = toggleFilter(f, g, v);
    expect(f).toEqual({ tags: ["wood"], formats: ["glb"], kinds: ["image"], categories: ["prop"], licenses: ["CC0-1.0"] });
  });

  it("single-valued groups replace and clear", () => {
    let f = toggleFilter({}, "tileSize", "16");
    expect(f.tileSize).toBe(16);
    f = toggleFilter(f, "tileSize", "32");
    expect(f.tileSize).toBe(32);
    f = toggleFilter(f, "tileSize", "32");
    expect(f.tileSize).toBeNull();
    expect(toggleFilter({}, "rigged", "true").rigged).toBe(true);
    expect(toggleFilter({ animated: true }, "animated", "true").animated).toBeNull();
    expect(toggleFilter({}, "status", "any").status).toBe("any");
  });

  it("taxonomy facets go to `facets` pairs", () => {
    const f = toggleFilter({}, "theme", "medieval");
    expect(f.facets).toEqual([["theme", "medieval"]]);
    expect(isActive(f, "theme", "medieval")).toBe(true);
    expect(toggleFilter(f, "theme", "medieval").facets).toBeUndefined();
  });

  it("chips list everything and can be removed one by one", () => {
    const f: FilterSpec = { packs: ["a"], tags: ["x", "y"], rigged: true, tileSize: 16, folder: "models/prop", facets: [["theme", "retro"]] as [string, string][] };
    const chips = activeChips(f);
    expect(chips.map((c) => c.label)).toEqual(["a", "x", "y", "rigged", "16 px tiles", "theme: retro", "folder: models/prop"]);
    let g = f;
    for (const c of chips) g = removeChip(g, c);
    expect(hasFilters(g)).toBe(false);
  });

  it("accepts the core's snake_case facet names", () => {
    expect(canonGroup("tile_size")).toBe("tileSize");
  });
});
