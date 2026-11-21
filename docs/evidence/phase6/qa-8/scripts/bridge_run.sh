#!/bin/bash
# usage: bridge_run.sh PORT XDG CATALOG ROOTS -- command...   (starts a release bridge, waits, runs the command, prints VmHWM, stops it)
PORT=$1; XDG=$2; CAT=$3; ROOTS=$4; shift 5
trap '' PIPE
if curl -s -o /dev/null http://127.0.0.1:$PORT/; then echo "port $PORT busy" >&2; exit 3; fi
XDG_DATA_HOME=$XDG ASSETARIUM_CATALOG=$CAT ASSETARIUM_ROOTS=$ROOTS ${BRIDGE:-/tmp/qa8/bin/assetarium-bridge} --addr 127.0.0.1:$PORT > /tmp/qa8/bridge-$PORT.log 2>&1 &
BP=$!
for i in $(seq 1 1200); do curl -s -o /dev/null http://127.0.0.1:$PORT/ 2>/dev/null && break; kill -0 $BP 2>/dev/null || { echo "bridge died" >&2; cat /tmp/qa8/bridge-$PORT.log >&2; exit 4; }; sleep 0.05; done
"$@"
grep -E "VmHWM" /proc/$BP/status | tr -s ' ' >&2
kill $BP; wait $BP 2>/dev/null
