#!/bin/bash
# start the bridge as nobody, run the M2 steps
cd /tmp
XDG_DATA_HOME=/tmp/qa8/m2/xdg ASSETARIUM_CATALOG=/tmp/qa8/m2/catalog ASSETARIUM_ROOTS=/tmp/qa8/m2/roots.toml setpriv --reuid=nobody --regid=nogroup --clear-groups /tmp/qa8/bin/assetarium-bridge --addr 127.0.0.1:1434 > /tmp/qa8/bridge-1434.log 2>&1 &
BP=$!
for i in $(seq 1 200); do curl -s -o /dev/null http://127.0.0.1:1434/ && break; sleep 0.05; done
S=/tmp/qa8/m2/src/m2
echo "== 1 failing: plain.png and sheet.png (TMX dependency) unreadable (chmod 000), SWF fails its paint budget"
chmod 000 $S/Art/plain.png $S/Maps/sheet.png
python3 /tmp/qa8/scripts/m2.py http://127.0.0.1:1434 failing-io
echo "== 2 same URLs again while failing"
python3 /tmp/qa8/scripts/m2.py http://127.0.0.1:1434 failing-io-again
echo "== 3 fixed: chmod 644"
chmod 644 $S/Art/plain.png $S/Maps/sheet.png
python3 /tmp/qa8/scripts/m2.py http://127.0.0.1:1434 fixed
echo "== 4 changed on disk: same size, other bytes, then restored (mtime restored too)"
cp -p $S/Art/plain.png /tmp/qa8/m2/plain.bak; python3 -c "import os;p='$S/Art/plain.png';n=os.path.getsize(p);st=os.stat(p);open(p,'wb').write(b'X'*n);os.utime(p,ns=(st.st_atime_ns,st.st_mtime_ns))"
python3 /tmp/qa8/scripts/m2.py http://127.0.0.1:1434 changed-on-disk 2>&1 | grep -E "plain|^\{" ; 
cp -p /tmp/qa8/m2/plain.bak $S/Art/plain.png
python3 /tmp/qa8/scripts/m2.py http://127.0.0.1:1434 restored 2>&1 | grep -E "plain"
kill $BP; wait $BP 2>/dev/null
