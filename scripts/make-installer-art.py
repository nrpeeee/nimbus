#!/usr/bin/env python3

import io, os, re
import cairosvg
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

S = 4  # draw at 4x and shrink, for smooth edges
OUT_SCALE = 3  # saved at 3x the nominal size: Windows stretches these to fit, and shrinking stays sharp on high-DPI screens
BG, SURF = (9, 11, 16), (13, 16, 23)           # canvas #090B10, chrome #0D1017
AMBER = (245, 158, 11)                          # #F59E0B
TEXT, MUTED = (248, 250, 252), (148, 163, 184)  # #F8FAFC, #94A3B8
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', 'apps', 'desktop', 'src-tauri', 'installer')
with open(os.path.join(HERE, '..', 'apps', 'desktop', 'src', 'components', 'NimbusLogo.tsx'), encoding='utf-8') as f:
    LOGO_SRC = f.read()


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def logo(size):
    get = lambda name: re.search(name + r" =\s*'([^']+)'", LOGO_SRC).group(1)
    svg = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">'
           f'<rect width="32" height="32" rx="8" fill="{get("NIMBUS_AMBER")}"/>'
           f'<path transform="{get("NIMBUS_MARK_TRANSFORM")}" d="{get("NIMBUS_MARK_PATH")}" fill="{get("NIMBUS_INK")}" fill-rule="evenodd"/></svg>')
    w = size * S
    return Image.open(io.BytesIO(cairosvg.svg2png(bytestring=svg.encode(), output_width=w, output_height=w))).convert('RGBA')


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


def background(w, h, glows):
    W, H = w * S, h * S
    im = Image.new('RGB', (W, H), BG)
    px = im.load()
    for y in range(H):
        c = lerp(BG, SURF, y / H * 0.9)
        for x in range(W):
            px[x, y] = c
    layer = Image.new('RGB', (W, H), (0, 0, 0))
    ld = ImageDraw.Draw(layer)
    for cx, cy, r, col in glows:
        ld.ellipse([(cx - r) * S, (cy - r) * S, (cx + r) * S, (cy + r) * S], fill=col)
    return ImageChops.add(im, layer.filter(ImageFilter.GaussianBlur(18 * S)))


def save(im, w, h, name):
    path = os.path.join(OUT, name)
    im.resize((w * OUT_SCALE, h * OUT_SCALE), Image.LANCZOS).convert('RGB').save(path, 'BMP')
    print(os.path.normpath(path))


os.makedirs(OUT, exist_ok=True)

w, h = 164, 314
im = background(w, h, [(82, 118, 80, (46, 30, 6)), (150, 10, 60, (16, 18, 26))])
mark = logo(76)
im.paste(mark, (((w - 76) // 2) * S, 82 * S), mark)
d = ImageDraw.Draw(im)
d.text((w * S / 2, 196 * S), 'Nimbus', font=font(22 * S), fill=TEXT, anchor='mm')
d.text((w * S / 2, 220 * S), 'media, organized', font=font(10 * S, False), fill=MUTED, anchor='mm')
d.rounded_rectangle([(w / 2 - 14) * S, 236 * S, (w / 2 + 14) * S, 238 * S], radius=S, fill=AMBER)
save(im, w, h, 'sidebar.bmp')

w, h = 150, 57
im = background(w, h, [(128, 28, 34, (40, 26, 5))])
mark = logo(34)
im.paste(mark, ((w - 34 - 12) * S, ((h - 34) // 2) * S), mark)
save(im, w, h, 'header.bmp')
save(im, w, h, 'uninstall-header.bmp')
