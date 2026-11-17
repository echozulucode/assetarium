# S1 identity replay (KayKit v5 -> v6.1)

Spike for plan section 3 rule 2. See `work-package.md`. Python 3.10, one dependency (`blake3`, pinned).

```
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt
GIT_OPTIONAL_LOCKS=0 git -C "<okf>" show 5e984888:sources/path-index.ndjson > out/v5.okf.ndjson
# resumable; rerun until it prints "done" (use timeout 170 if shell calls are capped)
.venv/bin/python hash_release.py "<v6.1 root>" out/v61.manifest.ndjson
# optional: in-RAM hashing cost of one pack -> out/ram.json
.venv/bin/python hash_release.py "<v6.1 root>" x --ram-pack "KayKit Dungeon Pack 1.1" --ram-out out/ram.json
.venv/bin/python reconcile.py out/v5.okf.ndjson out/v61.manifest.ndjson \
  "<okf>/generated/change-impact/collection-v5-to-v6-1-source-diff.json" \
  "<okf>/sources/path-index.ndjson" > report.md
```

Background processes started by a shell call may be killed when the call ends; run the hasher in the foreground in chunks instead.
`reconcile.py` exits 1 if any assertion fails. It writes `out/subpacks.yaml` and `out/decisions.ndjson` (both gitignored). Only paths, sizes and hashes are read; nothing from the asset folders is copied.
