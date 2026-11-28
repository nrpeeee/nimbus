#!/usr/bin/env python3
"""Build the bundled Inter web fonts (apps/desktop/public/fonts) from the upstream variable TTF.

    python3 apps/desktop/scripts/make-fonts.py path/to/Inter-VariableFont_opsz,wght.ttf     # needs: pip install fonttools brotli

Writes two WOFF2 files that keep both variable axes (wght 100-900, opsz 14-32), every OpenType feature and the font's
name table (copyright and license): InterVariable-latin.woff2 (Latin, Latin Extended, punctuation, arrows and the few
symbols the UI uses) and InterVariable-greek-cyrillic.woff2, which app.css loads only for text that needs it.
public/fonts/OFL.txt is the license that must travel with them.
"""
import os, sys
from fontTools import subset

src = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), '..', '..', '..', 'Inter-VariableFont_opsz,wght.ttf')
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'public', 'fonts')
LATIN = ('U+0000-024F,U+0259,U+02B0-02FF,U+0300-036F,U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2100-214F,U+2190-21FF,'
         'U+2212,U+2215,U+00D7,U+2022,U+2026,U+2116,U+2122,U+25A0-25FF,U+2605,U+2713,U+2715,U+FEFF,U+FFFD')
GREEK_CYRILLIC = 'U+0370-03FF,U+0400-04FF'

os.makedirs(out, exist_ok=True)
for name, ranges in (('InterVariable-latin.woff2', LATIN), ('InterVariable-greek-cyrillic.woff2', GREEK_CYRILLIC)):
    path = os.path.join(out, name)
    subset.main([src, f'--unicodes={ranges}', '--layout-features=*', '--name-IDs=*', '--flavor=woff2', f'--output-file={path}'])
    print(f'{os.path.normpath(path)}  {os.path.getsize(path) // 1024} KB')
