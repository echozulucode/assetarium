# Releasing Assetarium

Contract v5 §19.27.7 (WP-78). The flow is Iconarium's: one command sets the version, a pushed `v*` tag builds a **draft** GitHub Release, and installed copies update themselves once you publish it.

Nothing here runs by itself. Every step that publishes something (a push, a tag push, publishing the draft) is yours.

## One-time setup

1. Generate the updater signing key. It is written to `%USERPROFILE%\.tauri\assetarium-updater.key` (outside the repository), and its public key goes into `src-tauri/tauri.conf.json`:

   ```powershell
   just updater-key      # prompts for a passphrase
   git add -- src-tauri/tauri.conf.json
   git commit -m "Set updater public key"
   ```

   Back up the private key and its passphrase. Losing them strands every installed copy on its current version.

2. Add two repository secrets on GitHub (Settings → Secrets and variables → Actions):

   | Secret | Value |
   |---|---|
   | `TAURI_ASSETARIUM_KEY` | the contents of `assetarium-updater.key`, not a laptop path |
   | `TAURI_ASSETARIUM_PASS` | its passphrase (omit only for a key without one) |

   If you previously added the generic GitHub secrets, add the new names with the same values. No new key is needed just to rename the secrets.

3. Run the **Release dry run** workflow once (Actions → Release dry run → Run workflow). Download the `assetarium-installer` artifact, install it on a real machine and start it. Do this before the first tag, so the first tag is not also the first run of the release pipeline.

## Each release

| Step | Command | Notes |
|---|---|---|
| 1. Gate | `just ci` | On Windows, on the commit you will release |
| 2. Bump | `just bump patch --tag` (or `minor`, `major`, or an explicit `0.2.0`) | Sets `package.json`, `Cargo.toml` `[workspace.package] version` and `src-tauri/tauri.conf.json`, refreshes the lock files, commits and creates the annotated tag `vX.Y.Z`. **It never pushes.** A mistyped version is fixed with `git tag -d vX.Y.Z` and `git reset --hard HEAD~1` |
| 3. Push | `git push` then `git push origin vX.Y.Z` | The tag push starts `.github/workflows/release.yml` |
| 4. Wait | Actions → Release | `verify` checks the three versions against the tag and that the updater key is set, in seconds. `build` reruns `just check` and `just test` on exactly what ships, then builds and signs the installer |
| 5. Smoke-test | Releases → the new draft | Download `Assetarium_<version>_x64-setup.exe`, install it, open your catalog |
| 6. Publish | Edit the draft's notes, then **Publish** | Only now do installed copies see the update: `latest/download/latest.json` ignores drafts |

`just check-version X.Y.Z` checks the three files without changing anything (what the release workflow runs).

## What users see

- Installed copies check `https://github.com/echozulucode/assetarium/releases/latest/download/latest.json` once per launch. A failed check (offline, proxy) is silent.
- A newer published version shows as a dot on the Settings button. Settings → Updates → **Update to X.Y.Z** downloads it; **Restart to update** installs it (NSIS passive mode) and reopens the app.
- An update installs only if its signature matches the public key in `tauri.conf.json`.
- The installer is not Authenticode-signed, so Windows SmartScreen warns on first install ("More info → Run anyway").

## Local builds

`just build` uses `%USERPROFILE%\.tauri\assetarium-updater.key` by default.
To override it, set either `TAURI_ASSETARIUM_KEY_PATH` (file path) or
`TAURI_ASSETARIUM_KEY` (literal key). Set `TAURI_ASSETARIUM_PASS` for the
passphrase. In PowerShell, prompt for it without putting the value in command history:

```powershell
$env:TAURI_ASSETARIUM_PASS = Read-Host -MaskInput "Assetarium updater key passphrase"
try { just build } finally { Remove-Item Env:TAURI_ASSETARIUM_PASS -ErrorAction SilentlyContinue }
```

For standalone signing, run `node tools/tauri-signing.mjs sign "<artifact>"`
with the same inputs. The wrapper sets the standard Tauri names in the child
process only and ignores generic signing variables inherited from other projects.

| Recipe | Use |
|---|---|
| `just build` | Signed installer; uses the local key file or an explicit Assetarium key override |
| `just build-unsigned` | Installer without updater signing, for local testing only. Never release it: an installer without a `.sig` can never be offered as an update |
