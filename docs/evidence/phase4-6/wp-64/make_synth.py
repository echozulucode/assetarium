"""WP-64 synthetic pack for the bridge screenshots: content made here, safe to show and commit.

    python3 -I make_synth.py OUT_DIR [FONT.ttf]

Writes OUT_DIR/Synth Pack 1.0/: a 64x32 sprite sheet of 16x16 tiles, a 48x48 sprite, a
1.2 s chime (WAV, 22.05 kHz mono) and, when a font is given, a copy of it (the font viewer).
"""
import math
import shutil
import struct
import sys
import wave
from pathlib import Path

from PIL import Image, ImageDraw

out = Path(sys.argv[1]) / "Synth Pack 1.0"
(out / "Sprites").mkdir(parents=True, exist_ok=True)
(out / "Audio").mkdir(parents=True, exist_ok=True)

# Sprite sheet: 4 x 2 tiles of 16 px, each a different coloured shape on transparency.
colours = [(231, 76, 60), (46, 204, 113), (52, 152, 219), (241, 196, 15),
           (155, 89, 182), (26, 188, 156), (230, 126, 34), (236, 240, 241)]
sheet = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
d = ImageDraw.Draw(sheet)
for i, c in enumerate(colours):
    x, y = (i % 4) * 16, (i // 4) * 16
    if i % 3 == 0:
        d.ellipse([x + 2, y + 2, x + 13, y + 13], fill=c + (255,))
    elif i % 3 == 1:
        d.rectangle([x + 3, y + 3, x + 12, y + 12], fill=c + (255,))
    else:
        d.polygon([(x + 8, y + 2), (x + 14, y + 13), (x + 2, y + 13)], fill=c + (255,))
sheet.save(out / "Sprites" / "synth_tiles_16x16.png")

# A single sprite: a gem.
gem = Image.new("RGBA", (48, 48), (0, 0, 0, 0))
g = ImageDraw.Draw(gem)
g.polygon([(24, 4), (42, 18), (24, 44), (6, 18)], fill=(80, 170, 255, 255), outline=(20, 60, 140, 255))
g.polygon([(24, 4), (32, 18), (24, 44), (16, 18)], fill=(150, 210, 255, 255))
gem.save(out / "Sprites" / "synth_gem.png")

# Chime: two decaying partials.
rate, secs = 22050, 1.2
frames = bytearray()
for n in range(int(rate * secs)):
    t = n / rate
    v = math.exp(-3.0 * t) * (0.6 * math.sin(2 * math.pi * 880 * t) + 0.3 * math.sin(2 * math.pi * 1320 * t))
    frames += struct.pack("<h", int(max(-1.0, min(1.0, v)) * 32000))
with wave.open(str(out / "Audio" / "synth_chime.wav"), "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(rate)
    w.writeframes(bytes(frames))

if len(sys.argv) > 2:
    (out / "Fonts").mkdir(exist_ok=True)
    shutil.copyfile(sys.argv[2], out / "Fonts" / "synth_font.ttf")
print(out)
