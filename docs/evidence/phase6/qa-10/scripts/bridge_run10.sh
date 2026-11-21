#!/bin/bash
# usage: bridge_run10.sh PORT CATDIR -- command...  (release bridge on CATDIR; waits; runs the command; prints VmHWM; stops it)
PORT=$1; CAT=$2; shift 3
trap '' PIPE
if curl -s -o /dev/null http://127.0.0.1:$PORT/; then echo "port $PORT busy" >&2; exit 3; fi
XDG_DATA_HOME=$CAT/xdg ASSETARIUM_CATALOG=$CAT/catalog ASSETARIUM_ROOTS=$CAT/roots.toml ${BRIDGE:-/tmp/qa10/bin/assetarium-bridge} --addr 127.0.0.1:$PORT > /tmp/qa10/bridge-$PORT.log 2>&1 &
BP=$!
for i in $(seq 1 1200); do curl -s -o /dev/null http://127.0.0.1:$PORT/ 2>/dev/null && break; kill -0 $BP 2>/dev/null || { echo "bridge died" >&2; cat /tmp/qa10/bridge-$PORT.log >&2; exit 4; }; sleep 0.05; done
"$@"
grep -E "VmHWM" /proc/$BP/status | tr -s ' ' >&2
kill $BP; wait $BP 2>/dev/null
