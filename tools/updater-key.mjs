#!/usr/bin/env node
/**
 * One-time setup of the auto-update signing key.
 *
 *   just updater-key            # generate ~/.tauri/assetarium-updater.key (+ .pub), write the pubkey
 *
 * The private key stays in ~/.tauri (outside the repo). Back it up with its passphrase: losing it
 * strands every installed copy on its current version.
 */
import { existsSync, mkdirSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const dir = join(homedir(), ".tauri");
const key = join(dir, "assetarium-updater.key");
mkdirSync(dir, { recursive: true });
const shell = process.platform === "win32";
if (existsSync(key)) {
  console.log(`${key} already exists; reusing it (delete it first to generate a new key).`);
} else {
  const r = spawnSync(shell ? "npx.cmd" : "npx", ["tauri", "signer", "generate", "-w", key], { cwd: root, stdio: "inherit", shell });
  if (r.status !== 0) process.exit(r.status ?? 1);
}
const r = spawnSync(process.execPath, [join(root, "tools", "set-updater-pubkey.mjs"), `${key}.pub`], { stdio: "inherit" });
process.exit(r.status ?? 1);
