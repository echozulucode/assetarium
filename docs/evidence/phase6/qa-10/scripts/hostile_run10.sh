#!/bin/bash
# QA-10 check 3: each hostile input in its own pack; CLI analyze and thumbs (release, 1 thread) under
# /usr/bin/time -v. One TSV line per step: pack step rc elapsed_s maxrss_kB panics output.
set -u
H=/tmp/qa10/hpacks; C=/tmp/qa10/cats/hcat
export XDG_DATA_HOME=$C/xdg ASSETARIUM_CATALOG=$C/catalog ASSETARIUM_ROOTS=$C/roots.toml
CLI=/tmp/qa10/bin/assetarium-cli
meas() {
  local lab=$1; shift
  /usr/bin/time -v -o /tmp/qa10/t.out timeout 300 "$@" > /tmp/qa10/o.out 2> /tmp/qa10/e.out; local rc=$?
  local el=$(grep "Elapsed (wall" /tmp/qa10/t.out | awk '{print $NF}')
  local rss=$(grep "Maximum resident" /tmp/qa10/t.out | awk '{print $NF}')
  local pan=$(cat /tmp/qa10/e.out /tmp/qa10/o.out | grep -c -i "panick")
  printf "%s\t%s\trc=%s\t%s\t%s\tpanic=%s\t%s\n" "$PACK" "$lab" "$rc" "$el" "$rss" "$pan" "$(cat /tmp/qa10/o.out /tmp/qa10/e.out | tr '\n\t' '  ' | cut -c1-260)"
}
for d in ${@:-$(ls $H)}; do
  PACK=$d
  if ! grep -q "^\[packs.$PACK\]" $C/roots.toml 2>/dev/null; then
    $CLI pack add "$PACK" --from "$H/$d" --version 1.0.0 -q > /dev/null 2>/tmp/qa10/add.err || { echo "$PACK add failed: $(cat /tmp/qa10/add.err)"; continue; }
  fi
  meas analyze $CLI analyze "$PACK" --threads 1
  meas thumbs $CLI thumbs "$PACK" --threads 1
done
