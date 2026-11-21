#!/usr/bin/env python3
"""QA-9 N3: licence probes, one pack per folder (licence file + a 1x1 PNG). Rebuilt from QA-8's
m3-license.txt evidence (negation, html-href, positives) plus boundary probes. Generated text."""
import sys, zlib, struct
from pathlib import Path
out = Path(sys.argv[1])
def png(i):
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(bytes([0, i, 2, 3, 4]))) + ch(b"IEND", b"")
LEGAL = """Creative Commons Legal Code

CC0 1.0 Universal

    CREATIVE COMMONS CORPORATION IS NOT A LAW FIRM AND DOES NOT PROVIDE
    LEGAL SERVICES. DISTRIBUTION OF THIS DOCUMENT DOES NOT CREATE AN
    ATTORNEY-CLIENT RELATIONSHIP. CREATIVE COMMONS PROVIDES THIS
    INFORMATION ON AN "AS-IS" BASIS. CREATIVE COMMONS MAKES NO WARRANTIES
    REGARDING THE USE OF THIS DOCUMENT OR THE INFORMATION OR WORKS
    PROVIDED HEREUNDER, AND DISCLAIMS LIABILITY FOR DAMAGES RESULTING FROM
    THE USE OF THIS DOCUMENT OR THE INFORMATION OR WORKS PROVIDED
    HEREUNDER.

Statement of Purpose

The laws of most jurisdictions throughout the world automatically confer
exclusive Copyright and Related Rights (defined below) upon the creator
and subsequent owner(s) (each and all, an "owner") of an original work of
authorship and/or a database (each, a "Work").

For these and/or other purposes and motivations, and without any
expectation of additional consideration or compensation, the person
associating CC0 with a Work (the "Affirmer"), to the extent that he or she
is an owner of Copyright and Related Rights in the Work, voluntarily
elects to apply CC0 to the Work and publicly distribute the Work under its
terms, with knowledge of his or her Copyright and Related Rights in the
Work and the meaning and intended legal effect of CC0 on those rights.
"""
KENNEY = """

\tBlocky Characters (1.0)

\tCreated/distributed by Kenney (www.kenney.nl)
\tCreation date: 01-02-2020

\t\t\t------------------------------

\tLicense: (Creative Commons Zero, CC0)
\thttp://creativecommons.org/publicdomain/zero/1.0/

\tThis content is free to use in personal, educational and commercial projects.
\tSupport us by crediting Kenney or www.kenney.nl (this is not mandatory)

\t\t\t------------------------------

\tDonate:   http://support.kenney.nl
\tPatreon:  http://patreon.com/kenney/
"""
P = {
 # name: (file, text, expect)  expect: "CC0-1.0" or None
 "qa8-negation": ("License.txt", "This pack is not CC0. This End User License Agreement is a commercial licence from Example Studio.\n", None),
 "qa8-html-href": ("License.html", '<!DOCTYPE html><html><body><h1>End User Licence</h1><p>All rights reserved by Example Studio. <a href="https://example.invalid/shop/cc0-alternatives">store</a></p></body></html>', None),
 "pos-kenney": ("License.txt", KENNEY, "CC0-1.0"),
 "pos-legalcode": ("LICENSE", LEGAL, "CC0-1.0"),
 "pos-html-pdzero": ("License.html", '<!DOCTYPE html><html><body><p>Licence: <a href="https://creativecommons.org/publicdomain/zero/1.0/">CC0 1.0 Universal</a></p></body></html>', "CC0-1.0"),
 "pos-html-pdzero-text": ("License.html", '<html><body><p>These assets are CC0.</p><p>See https://creativecommons.org/publicdomain/zero/1.0/ for details.</p></body></html>', "CC0-1.0"),
 "pos-readme": ("README.md", "# Pack\nAll assets are released under CC0 1.0 (public domain).\n", "CC0-1.0"),
 "pos-no-attrib-then-cc0": ("License.txt", "No attribution required. CC0 1.0\n", "CC0-1.0"),
 # boundary probes (guard variants in the contract)
 "neg-isnt": ("License.txt", "This asset pack isn't CC0; it is licensed for use in one game only.\n", None),
 "neg-isnt-curly": ("License.txt", "This asset pack isn’t CC0, it is a commercial licence.\n", None),
 "neg-is-not-upper": ("License.txt", "THIS PACK IS NOT CC0.\n", None),
 "neg-non-hyphen": ("License.txt", "A non-CC0 commercial licence.\n", None),
 "neg-no": ("License.txt", "No CC0 here: commercial licence.\n", None),
 "neg-3words": ("License.txt", "This pack is not under a CC0 licence.\n", None),
 "neg-newline": ("License.txt", "This pack is not\nCC0 licensed.\n", None),
 "url-txt-foreign": ("License.txt", "Commercial licence. More at https://example.invalid/cc0-free/terms\n", None),
 "url-www-foreign": ("License.txt", "Commercial licence. More at www.example.invalid/cc0/terms\n", None),
 "html-bare-cc0": ("License.html", "<html><body><p>CC0</p></body></html>", None),
 "rtf-bare-cc0": ("EULA.rtf", r"{\rtf1\ansi{\fonttbl\f0 Arial;}\pard CC0 assets\par}", None),
 "rtf-pdzero": ("EULA.rtf", r"{\rtf1\ansi{\fonttbl\f0 Arial;}\pard These assets are CC0. https://creativecommons.org/publicdomain/zero/1.0/\par}", "CC0-1.0"),
 # beyond the contract's word list / window (observations, not contract failures)
 "obs-4words": ("License.txt", "This pack is not licensed under the CC0 licence.\n", "obs"),
 "obs-doesnt": ("License.txt", "This pack doesn't use CC0; commercial licence.\n", "obs"),
 "obs-never": ("License.txt", "These assets were never CC0. Commercial licence.\n", "obs"),
 "obs-not-ccz": ("License.txt", "This pack is not Creative Commons Zero. Commercial licence.\n", "obs"),
 "obs-bare-domain": ("License.txt", "Commercial licence. Terms: example.invalid/cc0-free\n", "obs"),
 "obs-period-newline": ("License.txt", "No credit required.\nCC0\n", "obs"),
}
import json
for i, (name, (fn, text, exp)) in enumerate(P.items()):
    d = out / name; d.mkdir(parents=True, exist_ok=True)
    (d / fn).write_text(text, encoding="utf-8"); (d / "a.png").write_bytes(png(i))
json.dump({k: v[2] for k, v in P.items()}, open(out / "expect.json", "w"))
