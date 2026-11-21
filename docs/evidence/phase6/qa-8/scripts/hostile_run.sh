#!/bin/bash
# QA-8 check 4: each hostile file in its own pack; analyze, thumbs (CLI, release, 1 thread) and the
# 2048/1024 views through a fresh release bridge. Prints one TSV line per step.
set -u
H=/tmp/qa8/hostile; C=/tmp/qa8/hcat
export XDG_DATA_HOME=$C/xdg ASSETARIUM_CATALOG=$C/catalog ASSETARIUM_ROOTS=$C/roots.toml
CLI=/tmp/qa8/bin/assetarium-cli
meas() { # label, cmd...
  local lab=$1; shift
  /usr/bin/time -f "%e\t%M" -o /tmp/qa8/t.out timeout 120 "$@" > /tmp/qa8/o.out 2> /tmp/qa8/e.out; local rc=$?
  local tm=$(cat /tmp/qa8/t.out | grep -v "Command" | tail -1)
  local pan=$(grep -c -i "panick" /tmp/qa8/e.out /tmp/qa8/o.out | awk -F: '{s+=$2} END{print s}')
  printf "%s\t%s\trc=%s\t%s\tpanic=%s\t%s\n" "$PACK" "$lab" "$rc" "$tm" "$pan" "$(tr '\n' ' ' < /tmp/qa8/o.out | cut -c1-220)"
}
for d in $(ls $H); do
  PACK=$(echo "$d" | tr '_' '-' | cut -c1-48)
  if ! grep -q "^\[packs.$PACK\]" $C/roots.toml 2>/dev/null; then
    $CLI pack add "$PACK" --from "$H/$d" --version 1.0.0 -q > /dev/null 2>/tmp/qa8/add.err || { echo "$PACK add failed: $(cat /tmp/qa8/add.err)"; continue; }
  fi
  meas analyze $CLI analyze "$PACK" --threads 1
  meas thumbs $CLI thumbs "$PACK" --threads 1
done
