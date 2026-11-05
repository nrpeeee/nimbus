#!/usr/bin/env python3
"""Draws the Windows installer's images (apps/desktop/src-tauri/installer/*.bmp) in Nimbus's colours.

    python3 scripts/make-installer-art.py            # needs Pillow: pip install pillow

sidebar.bmp is the welcome/finish page picture (nominal 164x314); header.bmp and uninstall-header.bmp are the strip
at the top of the other pages (nominal 150x57). They are saved at 3x so high-DPI screens don't pixelate them. NSIS only takes plain 24-bit BMP files.
"""
import os
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

S = 4  # draw at 4x and shrink, for smooth edges
OUT_SCALE = 3  # saved at 3x the nominal size: Windows stretches these to fit, and shrinking stays sharp on high-DPI screens
BG, SURF = (7, 11, 22), (15, 23, 41)
CYAN, VIO = (83, 217, 255), (181, 123, 255)
TEXT, MUTED = (232, 241, 255), (132, 149, 179)
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'apps', 'desktop', 'src-tauri', 'installer')


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def cloud(size):
    w = size * S
    k = w / 32
    mask = Image.new('L', (w, w), 0)
    d = ImageDraw.Draw(mask)
    for cx, cy, r in [(8.4, 20.7, 5.9), (16.25, 14.1, 9), (23.3, 19.8, 6.7)]:
        d.ellipse([(cx - r) * k, (cy - r) * k, (cx + r) * k, (cy + r) * k], fill=255)
    d.rectangle([8.4 * k, 19 * k, 23.3 * k, 26.5 * k], fill=255)
    d.rectangle([0, 26.5 * k, w, w], fill=0)
    grad = Image.new('RGB', (w, w))
    gp = grad.load()
    for y in range(w):
        for x in range(w):
            gp[x, y] = lerp(CYAN, VIO, min(1, (x + y) / (2 * w)))
    out = Image.new('RGBA', (w, w), (0, 0, 0, 0))
    out.paste(grad, (0, 0), mask)
    cut = Image.new('L', (w, w), 0)
    ImageDraw.Draw(cut).polygon([(14 * k, 15.3 * k), (14 * k, 22.7 * k), (21.2 * k, 19 * k)], fill=255)
    out.paste(Image.new('RGBA', (w, w), BG + (255,)), (0, 0), cut)
    return out


def font(size, bold=True):
    return ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf' % ('-Bold' if bold else ''), size)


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
    return ImageChops.add(im, layer.filter(ImageFilter.GaussianBlur(7 * S)))


def save(im, w, h, name):
    path = os.path.join(OUT, name)
    im.resize((w * OUT_SCALE, h * OUT_SCALE), Image.LANCZOS).convert('RGB').save(path, 'BMP')
    print(os.path.normpath(path))


os.makedirs(OUT, exist_ok=True)

w, h = 164, 314
im = background(w, h, [(150, 40, 60, (20, 40, 70)), (20, 300, 70, (35, 20, 70))])
mark = cloud(96)
im.paste(mark, (((w - 96) // 2) * S, 70 * S), mark)
d = ImageDraw.Draw(im)
d.text((w * S / 2, 196 * S), 'NIMBUS', font=font(22 * S), fill=TEXT, anchor='mm')
d.text((w * S / 2, 222 * S), 'media, organized', font=font(10 * S, False), fill=MUTED, anchor='mm')
d.rectangle([(w / 2 - 18) * S, 238 * S, (w / 2 + 18) * S, 239.5 * S], fill=CYAN)
save(im, w, h, 'sidebar.bmp')

w, h = 150, 57
im = background(w, h, [(130, 10, 40, (20, 40, 70))])
mark = cloud(40)
im.paste(mark, ((w - 40 - 10) * S, 8 * S), mark)
save(im, w, h, 'header.bmp')
save(im, w, h, 'uninstall-header.bmp')
