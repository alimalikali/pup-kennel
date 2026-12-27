"""Makes PortTag-SemiBold.ttf: the digits of Barlow Semi Condensed SemiBold, all equally wide.

The numbers on the port tags line up only when every digit has the same width. Barlow has such digits, but
Slint can't ask a font for them. So they become the normal digits of a small font of its own.

    python3 make-tag-font.py BarlowSemiCondensed-SemiBold.ttf PortTag-SemiBold.ttf

The input is ofl/barlowsemicondensed/BarlowSemiCondensed-SemiBold.ttf in github.com/google/fonts. Needs
fonttools.
"""

import sys

from fontTools import subset
from fontTools.ttLib import TTFont

NAME = "Port Tag"
SHOWN = "0123456789\N{EN DASH}"

source, target = sys.argv[1:]
font = TTFont(source)

rules = font["GSUB"].table
wide = {}
for record in rules.FeatureList.FeatureRecord:
    if record.FeatureTag == "tnum":
        for index in record.Feature.LookupListIndex:
            for table in rules.LookupList.Lookup[index].SubTable:
                wide.update(getattr(table, "ExtSubTable", table).mapping)
for table in font["cmap"].tables:
    table.cmap = {code: wide.get(glyph, glyph) for code, glyph in table.cmap.items()}

options = subset.Options(layout_features=[], name_IDs=[0, 1, 2, 4, 6, 13, 14], hinting=False)
cut = subset.Subsetter(options)
cut.populate(text=SHOWN)
cut.subset(font)
for record in font["name"].names:
    if record.nameID in (1, 4):
        record.string = NAME
    elif record.nameID == 2:
        record.string = "Regular"
    elif record.nameID == 6:
        record.string = NAME.replace(" ", "") + "-SemiBold"

widths = {font["hmtx"][glyph][0] for code, glyph in font.getBestCmap().items() if chr(code).isdigit()}
assert len(widths) == 1, f"the digits differ in width: {widths}"
font.save(target)
