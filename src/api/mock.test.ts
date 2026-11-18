// Mock search grammar vs the S5 query cases (spikes/s5-scale/queries.txt classes: word, two-word,
// phrase, exclusion, name-glob, path-glob, re, short-prefix, unicode, no-hit, facet-only,
// query-facet). The table runs on a small hand-built corpus where the expected asset names are
// written out by hand; a second suite compares the mock with a brute-force oracle on 1k
// generated assets.
import { describe, expect, it } from "vitest";
import { generateCatalog, idForRow, rowOfId, type MockAsset, type MockPack } from "./mocklib/generate";
import { buildIndex, countFacets, globToRegExp, parseQuery, searchMock } from "./mocklib/search";
import { createMockBackend } from "./mock";
import type { FilterSpec } from "./types";

// ---- hand-built corpus ----------------------------------------------------------------------------

const PACKS: MockPack[] = [
  { pack: "dungeon-kit", title: "Dungeon Kit", license: "CC0-1.0", commitToRepo: true, release: "1", assets: 0, available: true, kinds: [], subpacks: [], theme: "medieval" },
  { pack: "forest-pack", title: "Forest Pack", license: "CC0-1.0", commitToRepo: true, release: "1", assets: 0, available: true, kinds: [], subpacks: [], theme: "nature" },
  { pack: "pixel-tiles-16", title: "Pixel Tiles 16", license: "CC-BY-4.0", commitToRepo: false, release: "1", assets: 0, available: true, kinds: [], subpacks: [], theme: "retro" },
];

function mk(name: string, pack: string, path: string, tags: string[], extra: Partial<MockAsset> = {}): MockAsset {
  const ext = path.slice(path.lastIndexOf(".") + 1);
  const media: MockAsset["media"] = ext === "png" ? "image" : ext === "ogg" ? "audio" : "model";
  return {
    row: 0, id: "ast_" + name.slice(0, 8).toUpperCase().padEnd(8, "0"), handle: `${pack}/${name}`, name, kind: media, media, pack, subpack: null,
    category: "prop", tags, formats: [ext], paths: [path], rigged: false, animated: false, tile: null, active: true, facets: [["theme", "x"]], shape: 0, hue: 0, ...extra,
  };
}

const CORPUS: MockAsset[] = [
  mk("door_wood_a", "dungeon-kit", "models/prop/door_wood_a.glb", ["prop", "wood", "door"]),
  mk("door_iron_b", "dungeon-kit", "models/structure/door_iron_b.glb", ["structure", "iron"]),
  mk("door_wood_broken", "dungeon-kit", "models/prop/door_wood_broken.glb", ["prop", "wood", "broken"]),
  mk("pump_handle_a", "dungeon-kit", "models/prop/pump_handle_a.glb", ["prop", "metal"]),
  mk("kitchen_table_a", "dungeon-kit", "models/prop/kitchen_table_a.obj", ["furniture"]),
  mk("barrel_a", "dungeon-kit", "models/prop/barrel_a.glb", ["prop"]),
  mk("chest_a", "dungeon-kit", "models/prop/chest_a.glb", ["prop"]),
  mk("pie", "forest-pack", "models/food_kit/pie.glb", ["food"]),
  mk("tree_pine_a", "forest-pack", "models/vegetation/tree_pine_a.glb", ["nature"], { category: "vegetation" }),
  mk("pinecone_a", "forest-pack", "models/vegetation/pinecone_a.glb", ["nature"], { category: "vegetation" }),
  mk("jump_pad", "pixel-tiles-16", "tiles/jump_pad.png", ["pixel"], { category: "tile", tile: 16 }),
  mk("tile_01", "pixel-tiles-16", "tiles/tile_01.png", ["tile"], { category: "tile", tile: 16 }),
  mk("tile_1×1", "pixel-tiles-16", "tiles/tile_1×1.png", ["tile"], { category: "tile", tile: 16 }),
  mk("menù_icon", "pixel-tiles-16", "tiles/menù_icon.png", ["ui"], { category: "ui" }),
  mk("town_sheet_a", "pixel-tiles-16", "sheets/town_sheet_a.png", ["tileset"], { kind: "sheet", category: "tileset", tile: 16 }),
];
CORPUS.sort((a, b) => (a.name < b.name ? -1 : 1)).forEach((a, i) => (a.row = i));
const IX = buildIndex(CORPUS, PACKS);
const names = (rows: Uint32Array) => Array.from(rows, (r) => CORPUS[r].name);
const run = (q: string, f: FilterSpec = {}) => names(searchMock(IX, q, f));
const sorted = (a: string[]) => [...a].sort();

// (class, query, expected asset names): the class names and query shapes are S5's.
const S5_TABLE: [string, string, string[]][] = [
  ["word", "door", ["door_iron_b", "door_wood_a", "door_wood_broken"]],
  ["word", "pump", ["pump_handle_a"]],
  ["word", "barrel", ["barrel_a"]],
  ["two-word", "kitchen table", ["kitchen_table_a"]],
  ["two-word", "door wood", ["door_wood_a", "door_wood_broken"]],
  ["phrase", '"dungeon kit"', ["barrel_a", "chest_a", "door_iron_b", "door_wood_a", "door_wood_broken", "kitchen_table_a", "pump_handle_a"]],
  ["phrase", '"food_kit"', ["pie"]],
  ["exclusion", "door -broken", ["door_iron_b", "door_wood_a"]],
  ["exclusion", 'door -"wood"', ["door_iron_b"]],
  ["exclusion", "tile -1×1 -sheet", ["jump_pad", "menù_icon", "tile_01"]], // "tile" also matches the tiles/ folder
  ["name-glob", "*pump*", ["pump_handle_a"]],
  ["name-glob", "door_*", ["door_iron_b", "door_wood_a", "door_wood_broken"]],
  ["name-glob", "*_01*", ["tile_01"]],
  ["name-glob", "tree_?*", ["tree_pine_a"]],
  ["path-glob", "*/food_kit/**", ["pie"]],
  ["path-glob", "models/**/*door*", ["door_iron_b", "door_wood_a", "door_wood_broken"]],
  ["path-glob", "/models/vegetation/*", ["pinecone_a", "tree_pine_a"]],
  ["path-glob", "**/sheets/*", ["town_sheet_a"]],
  ["path-glob", "/prop/*", []],
  ["re", "re:pump|jump", ["jump_pad", "pump_handle_a"]],
  ["re", "re:^door_(wood|iron)_[ab]$", ["door_iron_b", "door_wood_a"]],
  ["re", "re:(chest|barrel)_", ["barrel_a", "chest_a"]],
  ["short-prefix", "pu", ["pump_handle_a"]],
  ["unicode", "1×1", ["tile_1×1"]],
  ["unicode", "ù", ["menù_icon"]],
  ["unicode", "menu\u0300", ["menù_icon"]], // decomposed input is NFC-normalized
  ["no-hit", "zzzzqx", []],
  ["no-hit", "sword shield zebra", []],
];

describe("mock search: S5 query classes", () => {
  for (const [cls, q, want] of S5_TABLE) {
    it(`${cls}: ${q}`, () => {
      expect(sorted(run(q))).toEqual(sorted(want));
    });
  }

  it("empty query lists everything in row order", () => {
    expect(run("")).toEqual(CORPUS.map((a) => a.name));
    expect(run("   ")).toEqual(CORPUS.map((a) => a.name));
  });

  it("an unterminated quote runs to the end of the query", () => {
    expect(run('"dungeon kit')).toEqual(run('"dungeon kit"'));
  });

  it("a lone '-' is a word, not an exclusion", () => {
    const p = parseQuery("door -");
    expect(p.kind === "terms" && p.terms.map((t) => [t.kind === "plain" ? t.text : "?", t.negated])).toEqual([["door", false], ["-", false]]);
  });

  it("facet-only and query-facet cases", () => {
    expect(sorted(run("", { kinds: ["image"] }))).toEqual(sorted(["jump_pad", "menù_icon", "tile_01", "tile_1×1", "town_sheet_a"])); // sheet counts for image
    expect(run("", { kinds: ["sheet"] })).toEqual(["town_sheet_a"]);
    expect(sorted(run("tile", { categories: ["tile"] }))).toEqual(["jump_pad", "tile_01", "tile_1×1"]);
    expect(sorted(run("", { packs: ["forest-pack"], tags: ["nature"] }))).toEqual(["pinecone_a", "tree_pine_a"]);
    expect(run("", { tags: ["nature", "food"] })).toEqual([]); // tags: all must match
    expect(sorted(run("", { formats: ["obj", "png"], packs: ["dungeon-kit"] }))).toEqual(["kitchen_table_a"]); // OR within a field, AND across
    expect(run("", { folder: "models/food_kit" })).toEqual(["pie"]);
    expect(sorted(run("", { tileSize: 16, licenses: ["CC-BY-4.0"] }))).toEqual(sorted(["jump_pad", "tile_01", "tile_1×1", "town_sheet_a"]));
  });

  it("status filter: active by default", () => {
    const ix = buildIndex([{ ...CORPUS.find((a) => a.name === "door_wood_a")!, active: false, row: 0 }, { ...CORPUS.find((a) => a.name === "door_iron_b")!, row: 1 }], PACKS);
    expect(searchMock(ix, "door", {}).length).toBe(1);
    expect(searchMock(ix, "door", { status: "any" }).length).toBe(2);
    expect(searchMock(ix, "door", { status: "tombstoned" }).length).toBe(1);
  });
});

describe("mock search: ranking and errors", () => {
  it("exact name first, whole-word before prefix before substring", () => {
    expect(run("barrel_a")[0]).toBe("barrel_a");
    expect(run("pine").slice(0, 2)).toEqual(["tree_pine_a", "pinecone_a"]); // word 60 > prefix 52
  });

  it("ties keep path (row) order", () => {
    expect(run("door")).toEqual(["door_iron_b", "door_wood_a", "door_wood_broken"]);
  });

  it("a bad regex or glob is an `invalid` error, not an empty result", () => {
    for (const q of ["re:(", "re:[a-", "*[ab", "*{a,b"]) {
      expect(() => searchMock(IX, q, {}), q).toThrowError(expect.objectContaining({ kind: "invalid" }));
    }
  });

  it("globToRegExp: path globs anchor at any directory unless they start with /", () => {
    expect(globToRegExp("*/food_kit/**", true).test("models/food_kit/pie.glb")).toBe(true);
    expect(globToRegExp("food_kit/*", true).test("models/food_kit/pie.glb")).toBe(true);
    expect(globToRegExp("/food_kit/*", true).test("models/food_kit/pie.glb")).toBe(false);
    expect(globToRegExp("*.glb", false).test("a/b.glb")).toBe(false); // * does not cross /
  });
});

describe("mock facet counts", () => {
  it("count the result set; kind counts include ancestors; groups match the DTO names", () => {
    const rows = searchMock(IX, "", {});
    const g = Object.fromEntries(countFacets(IX, rows).map((x) => [x.name, x]));
    expect(g.pack.values.find((v) => v.value === "dungeon-kit")?.count).toBe(7);
    expect(g.kind.values.find((v) => v.value === "image")?.count).toBe(5);
    expect(g.kind.values.find((v) => v.value === "sheet")?.count).toBe(1);
    expect(g.tileSize.values).toEqual([{ value: "16", count: 4 }]);
    expect(g.theme.values[0].value).toBe("x");
  });

  it("each count equals the result count with that value added as a filter", () => {
    const rows = searchMock(IX, "", {});
    for (const g of countFacets(IX, rows)) {
      if (g.name !== "pack" && g.name !== "category" && g.name !== "format") continue;
      const field = g.name === "pack" ? "packs" : g.name === "category" ? "categories" : "formats";
      for (const v of g.values) expect(searchMock(IX, "", { [field]: [v.value] }).length, `${g.name}=${v.value}`).toBe(v.count);
    }
  });
});

// ---- generated 1k catalog vs a brute-force oracle ------------------------------------------------

describe("mock search on 1k generated assets", () => {
  const cat = generateCatalog(1000);
  const ix = buildIndex(cat.assets, cat.packs);
  const title = (a: MockAsset) => cat.packs.find((p) => p.pack === a.pack)!.title.toLowerCase();
  const haystack = (a: MockAsset) => [a.name, ...a.paths, `${title(a)} ${a.subpack ?? ""}`, a.tags.join(" "), `${a.kind} ${a.category} ${a.facets.map((f) => f[1]).join(" ")}`, a.handle].join("\n").toLowerCase();
  const brute = (pred: (a: MockAsset) => boolean) => cat.assets.filter((a) => a.active && pred(a)).map((a) => a.row);
  const got = (q: string) => Array.from(searchMock(ix, q, {})).sort((a, b) => a - b);

  it("generated names are unique and rows follow the sort order", () => {
    expect(new Set(cat.assets.map((a) => a.pack + "/" + a.name)).size).toBe(1000);
    expect(cat.assets.every((a, i) => a.row === i)).toBe(true);
  });

  it("words, two words, phrases, exclusions", () => {
    expect(got("crate")).toEqual(brute((a) => haystack(a).includes("crate")));
    expect(got("tree pine")).toEqual(brute((a) => haystack(a).includes("tree") && haystack(a).includes("pine")));
    expect(got('"stone wall"')).toEqual(brute((a) => haystack(a).includes("stone wall")));
    expect(got("door -wood")).toEqual(brute((a) => haystack(a).includes("door") && !haystack(a).includes("wood")));
    expect(got("zzzzqx")).toEqual([]);
  });

  it("name globs and regexes", () => {
    expect(got("door_*")).toEqual(brute((a) => a.name.startsWith("door_")));
    expect(got("*_a")).toEqual(brute((a) => a.name.endsWith("_a")));
    expect(got("re:(chest|barrel)_")).toEqual(brute((a) => /(chest|barrel)_/i.test(a.name) || a.paths.some((p) => /(chest|barrel)_/i.test(p)) || /(chest|barrel)_/i.test(haystack(a).split("\n").slice(2).join("\n"))));
  });

  it("path globs", () => {
    expect(got("/models/**/*door*")).toEqual(brute((a) => a.paths.some((p) => /^models\/(.*\/)?[^/]*door[^/]*$/.test(p))));
    expect(got("*/vegetation/*")).toEqual(brute((a) => a.paths.some((p) => /^(.*\/)?[^/]*\/vegetation\/[^/]*$/.test(p))));
  });
});

describe("mock ids", () => {
  it("are a bijection of the row (no lookup table) and look like ast_ + 8 Crockford chars", () => {
    for (const r of [0, 1, 999, 250_000, 4_000_000]) {
      expect(idForRow(r)).toMatch(/^ast_[0-9A-HJKMNP-TV-Z]{8}$/);
      expect(rowOfId(idForRow(r))).toBe(r);
    }
    expect(rowOfId("ast_nope")).toBeUndefined();
    expect(new Set(Array.from({ length: 5000 }, (_, r) => idForRow(r))).size).toBe(5000);
  });
});

describe("mock backend (whole)", () => {
  it("search -> cards -> stale after a generation bump", async () => {
    const b = createMockBackend({ count: 1000 });
    const r = await b.search({ query: "crate", filters: {} });
    expect(r.rows.length).toBeGreaterThan(0);
    const cards = await b.getCards(r.generation, Array.from(r.rows.subarray(0, 5)), "crate");
    expect(cards.cards.map((c) => c.row)).toEqual(Array.from(r.rows.subarray(0, 5)));
    b.__bump();
    await expect(b.getCards(r.generation, [0])).rejects.toMatchObject({ kind: "stale" });
  });

  it("empty mode needs a catalog; set_catalog loads one", async () => {
    const b = createMockBackend({ mode: "empty", count: 1000 });
    expect((await b.getAppState()).setupNeeded).toBe(true);
    await expect(b.search({ query: "", filters: {} })).rejects.toMatchObject({ kind: "no_catalog" });
    expect((await b.setCatalog("C:\\Projects\\assetarium-catalog")).setupNeeded).toBe(false);
    await expect(b.setCatalog("D:\\game-assets\\pack")).rejects.toMatchObject({ kind: "invalid" });
  });
});
