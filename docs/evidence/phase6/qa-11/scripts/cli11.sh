#!/bin/bash
# QA-11 check 2 (CLI side): each pack dir of $H in one catalog; CLI analyze and thumbs (release, 1 thread,
# default sizes 128+256) under /usr/bin/time -v. TSV: pack step rc wall maxrss_MB panics output
set -u
H=${H:-/tmp/qa11/hpacks}; C=${C:-/tmp/qa11/cats/hcat}; CLI=${CLI:-/work/assetarium/target/release/assetarium-cli}
export XDG_DATA_HOME=$C/xdg ASSETARIUM_CATALOG=$C/catalog ASSETARIUM_ROOTS=$C/roots.toml
meas() {
  local lab=$1; shift
  /usr/bin/time -v -o /tmp/qa11/t.out timeout 300 "$@" > /tmp/qa11/o.out 2> /tmp/qa11/e.out; local rc=$?
  local el=$(grep "Elapsed (wall" /tmp/qa11/t.out | awk '{print $NF}')
  local rss=$(grep "Maximum resident" /tmp/qa11/t.out | awk '{print int($NF/1024)}')
  local pan=$(cat /tmp/qa11/e.out /tmp/qa11/o.out | grep -c -i "panick")
  printf "%s\t%s\trc=%s\t%s\t%s\tpanic=%s\t%s\n" "$PACK" "$lab" "$rc" "$el" "$rss" "$pan" "$(cat /tmp/qa11/o.out /tmp/qa11/e.out | tr '\n\t' '  ' | cut -c1-240)"
}
for d in ${@:-$(ls $H)}; do
  PACK=$(echo "$d" | tr 'A-Z_.' 'a-z--' | cut -c1-60)
  if ! grep -q "^\[packs.$PACK\]" $C/roots.toml 2>/dev/null; then
    $CLI pack add "$PACK" --from "$H/$d" --version 1.0.0 -q > /dev/null 2>/tmp/qa11/add.err || { echo "$PACK add failed: $(cat /tmp/qa11/add.err)"; continue; }
  fi
  meas analyze $CLI analyze "$PACK" --threads 1
  meas thumbs $CLI thumbs "$PACK" --threads 1
done
