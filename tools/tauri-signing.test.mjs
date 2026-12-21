import assert from "node:assert/strict";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { signingEnvironment } from "./tauri-signing.mjs";

const other = {
  TAURI_SIGNING_PRIVATE_KEY: "other",
  TAURI_SIGNING_PRIVATE_KEY_PATH: "other-path",
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "other-pass",
  tauri_signing_private_key: "mixed-case-other",
  UNRELATED: "keep",
};
const home = resolve("test-home");

test("default build uses only the Assetarium key file, not inherited Tauri credentials", () => {
  const expected = join(home, ".tauri", "assetarium-updater.key");
  assert.deepEqual(signingEnvironment(other, "build", home), {
    keyFile: expected, child: { UNRELATED: "keep", TAURI_SIGNING_PRIVATE_KEY: expected },
  });
});

test("literal key and passphrase map to Tauri for build and standalone signing", () => {
  for (const mode of ["build", "sign"]) {
    assert.deepEqual(signingEnvironment({ ...other, TAURI_ASSETARIUM_KEY: "fixture", TAURI_ASSETARIUM_PASS: "" }, mode).child, {
      UNRELATED: "keep", TAURI_SIGNING_PRIVATE_KEY: "fixture", TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "",
    });
  }
});

test("path overrides are absolute and mapped to the right Tauri variable", () => {
  const input = { ...other, TAURI_ASSETARIUM_KEY_PATH: "keys/test key", TAURI_ASSETARIUM_PASS: "fixture" };
  const keyFile = resolve(home, input.TAURI_ASSETARIUM_KEY_PATH);
  const { child } = signingEnvironment(input, "sign", home, home);
  assert.deepEqual(child, {
    UNRELATED: "keep", TAURI_SIGNING_PRIVATE_KEY_PATH: keyFile, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "fixture",
  });
  assert.equal(signingEnvironment(input, "build", home, home).child.TAURI_SIGNING_PRIVATE_KEY, keyFile);
});

test("two Assetarium key inputs fail instead of silently picking one", () => {
  assert.throws(() => signingEnvironment({
    TAURI_ASSETARIUM_KEY: "fixture", TAURI_ASSETARIUM_KEY_PATH: "fixture-path",
  }, "build"), /Set only one/);
});
