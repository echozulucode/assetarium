// Minimal typings for the few Node APIs the fixture tests use (no @types/node in this project).
declare module "node:fs" {
  export function existsSync(path: string | URL): boolean;
  export function readdirSync(path: string | URL): string[];
  export function readFileSync(path: string | URL): { buffer: ArrayBuffer; byteOffset: number; byteLength: number };
  export function readFileSync(path: string | URL, encoding: "utf8"): string;
}
