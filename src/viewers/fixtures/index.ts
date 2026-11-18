// Mock-mode media. The mock backend's `packUrl` returns placeholders, so in mock mode the viewers
// take their bytes from here instead (urls.ts). Everything is generated; blob URLs are cached.
import { buildGlb } from "./glb";
import { imagePng, sheetPng } from "./png";
import { wavBytes } from "./wav";

export type FixtureRole = "model" | "clips" | "image" | "sheet" | "audio" | "font";

/** Own clip of the generated model, and the clip names the mock backend lists for compatible files. */
export const MOCK_CLIP_NAMES = { own: ["Sway"], shared: ["idle", "walk", "run", "wave"] } as const;

const cache = new Map<FixtureRole, string>();

function make(role: FixtureRole): string {
  const blob = (b: Uint8Array, type: string) => URL.createObjectURL(new Blob([b as BlobPart], { type }));
  switch (role) {
    case "model":
      return blob(buildGlb({ clips: [...MOCK_CLIP_NAMES.own] }), "model/gltf-binary");
    case "clips":
      return blob(buildGlb({ mesh: false, clips: [...MOCK_CLIP_NAMES.shared] }), "model/gltf-binary");
    case "image":
      return blob(imagePng().png, "image/png");
    case "sheet":
      return blob(sheetPng().png, "image/png");
    case "audio":
      return blob(wavBytes(), "audio/wav");
    case "font":
      // No font is generated; screenshot and selftest harnesses may route this path.
      return "/__fixtures/sample.ttf";
  }
}

export function fixtureUrl(role: FixtureRole): string {
  let u = cache.get(role);
  if (!u) {
    u = make(role);
    cache.set(role, u);
  }
  return u;
}
