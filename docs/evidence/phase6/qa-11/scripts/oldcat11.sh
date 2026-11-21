#!/bin/bash
# QA-11 check 5: an older catalog opened with HEAD. usage: oldcat11.sh TAG OLD_CLI
# packs: syn = gen_pack10 (10 .blend + FBX/SWF/TMX/DXF/OBJ), plain = gen_pack8 (WP-72 formats, no .blend),
# kk = KayKit-like rigs. Old build: add, analyze, thumbs. HEAD: dump, scan, dump, scan, dump; then the
# HEAD bridge opens a fresh copy of the old catalog (open only), dump.
set -u
TAG=$1; OLD=$2; NEW=/tmp/qa11/bin/assetarium-cli; C=/tmp/qa11/cats/old-$TAG; rm -rf $C $C-bridge
e() { XDG_DATA_HOME=$1/xdg ASSETARIUM_CATALOG=$1/catalog ASSETARIUM_ROOTS=$1/roots.toml "${@:2}"; }
for p in "syn /tmp/qa11/synpack" "plain /tmp/qa11/synpack8" "kk /tmp/qa11/kaykit"; do set -- $p; e $C $OLD pack add $1 --from $2 --version 1.0.0 -q; done
e $C $OLD analyze 2>&1 | grep -E "^[a-z]+:|by analyzer" ; e $C $OLD thumbs 2>&1 | grep "^thumbs:"
cp -a $C $C-bridge
D="python3 -I /tmp/qa11/scripts/dumpcat.py"
echo "## old build state"; $D $C packs meta claims flags
echo "## HEAD scan 1"; e $C $NEW scan 2>&1 | tail -4; $D $C packs meta claims flags
echo "## HEAD scan 2"; e $C $NEW scan 2>&1 | tail -1; $D $C packs meta claims flags
echo "## HEAD thumbs"; e $C $NEW thumbs 2>&1 | grep "^thumbs:"; e $C $NEW thumbs 2>&1 | grep "^thumbs:"
echo "## HEAD analyze"; e $C $NEW analyze 2>&1 | grep -E "^[a-z]+:|by analyzer"; $D $C packs meta claims flags
echo "## HEAD bridge opens the old catalog copy"
XDG_DATA_HOME=$C-bridge/xdg ASSETARIUM_CATALOG=$C-bridge/catalog ASSETARIUM_ROOTS=$C-bridge/roots.toml /tmp/qa11/bin/assetarium-bridge --addr 127.0.0.1:14399 > /tmp/qa11/oldcat-bridge.log 2>&1 &
BP=$!; for i in $(seq 1 200); do curl -s -o /dev/null http://127.0.0.1:14399/ && break; sleep 0.1; done; sleep 3
curl -s -X POST -H "Origin: http://localhost:1420" -H "Content-Type: application/json" -d '{"q":{"query":""}}' http://127.0.0.1:14399/api/search | head -c 16 | xxd | head -1
kill $BP; wait $BP 2>/dev/null; $D $C-bridge packs meta claims flags
