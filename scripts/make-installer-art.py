#!/usr/bin/env python3
"""Redraw the Windows installer's sidebar and header pictures: the flat Nimbus cloud on graphite. The path and colors come
from apps/desktop/src/components/NimbusLogo.tsx, like the app icons (apps/desktop/scripts/gen-icons.py).
Needs: pip install pillow, and resvg_py or cairosvg."""
import io, os, re
from PIL import Image, ImageDraw, ImageFont

S = 4  # draw at 4x and shrink, for smooth edges
OUT_SCALE = 3  # saved at 3x the nominal size: Windows stretches these to fit, and shrinking stays sharp on high-DPI screens
TEXT, MUTED = '#EDEDEE', '#929298'
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', 'apps', 'desktop', 'src-tauri', 'installer')
with open(os.path.join(HERE, '..', 'apps', 'desktop', 'src', 'components', 'NimbusLogo.tsx'), encoding='utf-8') as f:
    LOGO_SRC = f.read()


def const(name):
    return re.search(name + r" =\s*'([^']+)'", LOGO_SRC).group(1)


AMBER, BG = const('NIMBUS_AMBER'), const('NIMBUS_CANVAS')


def logo(width):
    """The cloud alone, cropped to its own bounds (22 x 16.2 at 5, 7.9), as the app draws it."""
    w = width * S
    h = round(w * 16.2 / 22)
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="5 7.9 22 16.2">'
           f'<path d="{const("NIMBUS_MARK_PATH")}" fill="{AMBER}" fill-rule="evenodd"/></svg>')
    try:
        import resvg_py  # a plain wheel, works on Windows; cairosvg needs the cairo library
        data = bytes(resvg_py.svg_to_bytes(svg_string=svg, width=w, height=h))
    except ImportError:
        import cairosvg
        data = cairosvg.svg2png(bytestring=svg.encode(), output_width=w, output_height=h)
    return Image.open(io.BytesIO(data)).convert('RGBA')


def font(size, bold=True):
    candidates = (
        [
            '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf',
            'C:/Windows/Fonts/segoeuib.ttf',
            'C:/Windows/Fonts/arialbd.ttf',
            '/System/Library/Fonts/Supplemental/Arial Bold.ttf',
            '/Library/Fonts/Arial Bold.ttf',
        ]
        if bold
        else [
            '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',
            'C:/Windows/Fonts/segoeui.ttf',
            'C:/Windows/Fonts/arial.ttf',
            '/System/Library/Fonts/Supplemental/Arial.ttf',
            '/Library/Fonts/Arial.ttf',
        ]
    )
    for path in candidates:
        if os.path.isfile(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def background(w, h):
    return Image.new('RGB', (w * S, h * S), BG)


def save(im, w, h, name):
    path = os.path.join(OUT, name)
    im.resize((w * OUT_SCALE, h * OUT_SCALE), Image.LANCZOS).convert('RGB').save(path, 'BMP')
    print(os.path.normpath(path))


os.makedirs(OUT, exist_ok=True)

w, h = 164, 314
im = background(w, h)
mark = logo(84)
im.paste(mark, ((im.width - mark.width) // 2, 92 * S), mark)
d = ImageDraw.Draw(im)
d.text((w * S / 2, 196 * S), 'Nimbus', font=font(22 * S), fill=TEXT, anchor='mm')
d.text((w * S / 2, 220 * S), 'media, organized', font=font(10 * S, False), fill=MUTED, anchor='mm')
d.rounded_rectangle([(w / 2 - 14) * S, 236 * S, (w / 2 + 14) * S, 238 * S], radius=S, fill=AMBER)
save(im, w, h, 'sidebar.bmp')

w, h = 150, 57
im = background(w, h)
mark = logo(38)
im.paste(mark, (im.width - mark.width - 12 * S, (im.height - mark.height) // 2), mark)
save(im, w, h, 'header.bmp')
save(im, w, h, 'uninstall-header.bmp')
