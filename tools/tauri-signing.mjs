import { statSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));

export function signingEnvironment(env, mode, home = homedir(), cwd = process.cwd()) {
  const key = env.TAURI_ASSETARIUM_KEY;
  const path = env.TAURI_ASSETARIUM_KEY_PATH;
  if (key && path) {
    throw new Error("Set only one of TAURI_ASSETARIUM_KEY and TAURI_ASSETARIUM_KEY_PATH.");
  }
  const keyFile = key ? undefined : path
    ? resolve(cwd, path)
    : join(home, ".tauri", "assetarium-updater.key");
  const child = { ...env };
  // Never fall back to a generic key or password inherited from another project.
  for (const name of Object.keys(child)) {
    if (/^TAURI_SIGNING_PRIVATE_KEY(?:_PATH|_PASSWORD)?$/i.test(name)
      || /^TAURI_ASSETARIUM_(?:KEY|KEY_PATH|PASS)$/i.test(name)) delete child[name];
  }
  if (key && mode === "sign") child.TAURI_SIGNING_PRIVATE_KEY = key;
  else if (mode === "sign") child.TAURI_SIGNING_PRIVATE_KEY_PATH = keyFile;
  else child.TAURI_SIGNING_PRIVATE_KEY = key || keyFile;
  // An explicit empty string is valid for a key without a passphrase.
  if (env.TAURI_ASSETARIUM_PASS !== undefined) {
    child.TAURI_SIGNING_PRIVATE_KEY_PASSWORD = env.TAURI_ASSETARIUM_PASS;
  }
  return { child, keyFile };
}

function main([mode, artifact, ...extra]) {
  if (extra.length || !(mode === "build" && artifact === undefined || mode === "sign" && artifact)) {
    console.error("Usage: node tools/tauri-signing.mjs build | sign <artifact>");
    return 1;
  }
  try {
    const { child, keyFile } = signingEnvironment(process.env, mode);
    if (keyFile && !statSync(keyFile, { throwIfNoEntry: false })?.isFile()) {
      console.error("Assetarium updater key file not found. Run just updater-key or set TAURI_ASSETARIUM_KEY / TAURI_ASSETARIUM_KEY_PATH.");
      return 1;
    }
    const args = mode === "build"
      ? ["build", "--config", "src-tauri/tauri.bundle.conf.json"]
      : ["signer", "sign", "--", resolve(artifact)];
    const result = spawnSync(process.execPath, [
      join(root, "node_modules", "@tauri-apps", "cli", "tauri.js"), ...args,
    ], { cwd: root, env: child, stdio: "inherit" });
    if (result.error) console.error("Could not start the Tauri CLI.");
    return result.status ?? 1;
  } catch (error) {
    if (error.code) console.error("Could not access the Assetarium updater key file.");
    else console.error(error.message);
    return 1;
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
