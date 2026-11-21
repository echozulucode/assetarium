#!/bin/bash
# M2 extra: changed-on-disk at an uncached size (512), and CLI thumbs (as nobody) failing then --force after the fix.
S=/tmp/qa8/m2/src/m2; export XDG_DATA_HOME=/tmp/qa8/m2/xdg ASSETARIUM_CATALOG=/tmp/qa8/m2/catalog ASSETARIUM_ROOTS=/tmp/qa8/m2/roots.toml
cd /tmp
NB="setpriv --reuid=nobody --regid=nogroup --clear-groups"
ID=$(python3 -c "import sqlite3;c=sqlite3.connect('file:/tmp/qa8/m2/xdg/com.echozed.assetarium/index.sqlite3?mode=ro',uri=True);print(c.execute(\"select asset_id from files where rel_path='Maps/sheet.png'\").fetchone()[0])")
echo "sheet.png asset $ID"
chmod 000 $S/Maps/sheet.png
echo "== CLI thumbs as nobody while sheet.png is unreadable"; $NB /tmp/qa8/bin/assetarium-cli thumbs m2 --size 512 2>&1 | tail -1
chmod 644 $S/Maps/sheet.png
echo "== CLI thumbs again (no --force) after the fix"; $NB /tmp/qa8/bin/assetarium-cli thumbs m2 --size 512 2>&1 | tail -1
echo "== CLI thumbs --force"; $NB /tmp/qa8/bin/assetarium-cli thumbs m2 --size 512 --force 2>&1 | tail -1
$NB env XDG_DATA_HOME=$XDG_DATA_HOME ASSETARIUM_CATALOG=$ASSETARIUM_CATALOG ASSETARIUM_ROOTS=$ASSETARIUM_ROOTS /tmp/qa8/bin/assetarium-bridge --addr 127.0.0.1:1434 > /tmp/qa8/bridge-1434.log 2>&1 &
BP=$!; for i in $(seq 1 200); do curl -s -o /dev/null http://127.0.0.1:1434/ && break; sleep 0.05; done
V=$(python3 -c "
import sys,struct; sys.argv=['x','http://127.0.0.1:1434']; exec(open('/tmp/qa8/scripts/cards.py').read())
b=post('search',{'q':{'query':'','filters':{}}},raw=True); c,g=struct.unpack('<Iq',b[4:16]); rows=list(struct.unpack(f'<{c}I',b[16:]))
print([x['thumbVersion'] for x in post('get_cards',{'generation':g,'rows':rows})['cards'] if x['id']=='$ID'][0])")
echo "== bridge after --force: 512 for sheet.png v=$V"; curl -s -D - -o /tmp/qa8/m2/s.png "http://127.0.0.1:1434/thumb/$ID/512?v=$V" | grep -i -E "^HTTP|cache-control|etag"; file /tmp/qa8/m2/s.png
echo "== changed on disk (same size+mtime), size 1024 never rendered (sheet.png is not raster -> try 64)"
cp -p $S/Maps/sheet.png /tmp/qa8/m2/sheet.bak; python3 -c "import os;p='$S/Maps/sheet.png';n=os.path.getsize(p);st=os.stat(p);open(p,'wb').write(b'X'*n);os.utime(p,ns=(st.st_atime_ns,st.st_mtime_ns))"
curl -s -D - -o /tmp/qa8/m2/c.png "http://127.0.0.1:1434/thumb/$ID/64?v=$V" | grep -i -E "^HTTP|cache-control|etag"; sha256sum /tmp/qa8/m2/c.png | cut -c1-10
cp -p /tmp/qa8/m2/sheet.bak $S/Maps/sheet.png
echo "== restored, same URL"; curl -s -D - -o /tmp/qa8/m2/r.png "http://127.0.0.1:1434/thumb/$ID/64?v=$V" | grep -i -E "^HTTP|cache-control|etag"; sha256sum /tmp/qa8/m2/r.png | cut -c1-10
kill $BP; wait $BP 2>/dev/null
