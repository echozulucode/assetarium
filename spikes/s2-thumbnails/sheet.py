#!/usr/bin/env python3 -I
"""Contact sheets. Usage: sheet.py <sample.json> <cpu_dir> <three_dir|-> <checks.csv|-> <outprefix>
Each cell: A' (left) and B-emu (right) at 128 px on a checker background, label under the pair,
failing cells get a red border. Sheets of 25 models (5x5)."""
import sys, json, csv, os
from PIL import Image, ImageDraw, ImageFont
sample, cpu, three, checks, prefix = sys.argv[1:6]
models = json.load(open(sample))["models"]
fails = {}
if checks != "-" and os.path.exists(checks):
    for r in csv.DictReader(open(checks)):
        if r["result"] == "fail": fails.setdefault(int(r["id"]), []).append(r["check"])
S = 128; PAIR = S * 2 + 6; LAB = 28; CW = PAIR + 8; CH = S + LAB + 8; COLS = 4; PER = 20
font = ImageFont.load_default()
def checker(n):
    im = Image.new("RGB", (n, n)); d = ImageDraw.Draw(im)
    for y in range(0, n, 8):
        for x in range(0, n, 8):
            c = (200, 200, 200) if (x // 8 + y // 8) % 2 == 0 else (232, 232, 232)
            d.rectangle([x, y, x + 7, y + 7], fill=c)
    return im
bg = checker(S)
def load(d, i):
    p = os.path.join(d, "%03d.png" % i)
    if d == "-" or not os.path.exists(p): return None
    return Image.open(p).convert("RGBA").resize((S, S), Image.LANCZOS)
sheets = (len(models) + PER - 1) // PER
for s in range(sheets):
    chunk = models[s * PER:(s + 1) * PER]
    rows = (len(chunk) + COLS - 1) // COLS
    sh = Image.new("RGB", (COLS * CW, rows * CH), (255, 255, 255)); d = ImageDraw.Draw(sh)
    for k, m in enumerate(chunk):
        cx, cy = (k % COLS) * CW, (k // COLS) * CH
        for j, dirn in enumerate((cpu, three)):
            cell = bg.copy(); im = load(dirn, m["id"])
            if im is not None: cell.paste(im, (0, 0), im)
            sh.paste(cell, (cx + 4 + j * (S + 6), cy + 4))
        name = os.path.basename(m["path"])
        d.text((cx + 4, cy + S + 6), "%03d %s %s" % (m["id"], m["stratum"].replace("kaykit", "KK").replace("kenney", "KN"), name[:28]), fill=(0, 0, 0), font=font)
        if m["id"] in fails:
            d.rectangle([cx + 1, cy + 1, cx + CW - 3, cy + CH - 3], outline=(220, 0, 0), width=3)
            d.text((cx + 4, cy + S + 17), ",".join(fails[m["id"]])[:48], fill=(200, 0, 0), font=font)
    sh.save("%s-%02d.png" % (prefix, s + 1), optimize=True)
print("sheets:", sheets)
