"""Takes the rule out of the Barlow fonts that draws two hyphens as one long dash.

Commands are full of options such as --port, and people have to see both hyphens.

    python3 split-hyphens.py Barlow-Regular.ttf Barlow-Medium.ttf Barlow-SemiBold.ttf

The files are changed in place. They come from ofl/barlow in github.com/google/fonts. Needs fonttools.
"""

import sys

from fontTools.ttLib import TTFont

for path in sys.argv[1:]:
    font = TTFont(path)
    for lookup in font["GSUB"].table.LookupList.Lookup:
        for table in lookup.SubTable:
            table = getattr(table, "ExtSubTable", table)
            if table.LookupType == 4:
                table.ligatures.pop("hyphen", None)
    font.save(path)
