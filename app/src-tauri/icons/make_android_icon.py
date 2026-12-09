"""Draws the Android launcher icons: the lime check on black, like the Mac icon.

Run:  python3 make_android_icon.py   -> icons/android/...
`npm run android:build` copies them into the Android project.

Android (8+) builds the icon from 2 layers of 108dp. The launcher cuts the
shape (circle, squircle...), so the check stays inside the middle 66dp.
Older Android uses ic_launcher.png / ic_launcher_round.png.
"""
import os
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageChops

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, 'android')
LIME = (198, 255, 61)
S = 1296  # 108dp at 12 px/dp; scaled down per density

# The Mac check, in a 1024 box.
CHECK = [(318, 528), (454, 662), (716, 372)]
WIDTH = 118


def check_points(scale, cx, cy):
    """Check points centered on (cx, cy), scaled from the 1024 box."""
    xs = [p[0] for p in CHECK]
    ys = [p[1] for p in CHECK]
    mx, my = (min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2
    return [(cx + (x - mx) * scale, cy + (y - my) * scale) for x, y in CHECK]


def stroke(size, pts, w):
    m = Image.new('L', (size, size), 0)
    d = ImageDraw.Draw(m)
    d.line(pts, fill=255, width=int(w), joint='curve')
    r = w / 2
    for x, y in (pts[0], pts[-1], pts[1]):
        d.ellipse((x - r, y - r, x + r, y + r), fill=255)
    return m


def background(size):
    """Near-black with a soft lime glow from the bottom, like the Mac icon."""
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32) / size
    base = np.zeros((size, size, 3), np.float32)
    base[:] = (14, 16, 14)
    top = np.clip(1 - yy * 1.4, 0, 1)[..., None]
    base += top * np.array((14, 16, 14), np.float32)
    glow = np.exp(-(((xx - .5) / .42) ** 2 + ((yy - .86) / .3) ** 2))[..., None]
    base += glow * np.array((48, 64, 14), np.float32)
    return Image.fromarray(np.clip(base, 0, 255).astype(np.uint8), 'RGB').convert('RGBA')


def foreground(size):
    """The glass check with its glow, on a clear layer."""
    scale = size / 1296 * 1.02  # check spans about 40% of 108dp: inside the 66dp safe zone
    pts = check_points(scale * 1.0, size * .5, size * .52)
    w = WIDTH * scale
    mask = stroke(size, pts, w)

    layer = Image.new('RGBA', (size, size), (0, 0, 0, 0))
    # Glow
    glow = mask.filter(ImageFilter.GaussianBlur(w * .55))
    glow = glow.point(lambda v: int(v * .75))
    layer.paste(Image.new('RGBA', (size, size), LIME + (255,)), (0, 0), glow)
    # Body: a top-to-bottom gradient, lighter at the top.
    yy = np.linspace(0, 1, size, dtype=np.float32)[:, None]
    top = np.array((214, 240, 140), np.float32)
    bot = np.array((176, 232, 64), np.float32)
    grad = (top * (1 - yy[..., None]) + bot * yy[..., None]) * np.ones((1, size, 1), np.float32)
    body = Image.fromarray(grad.astype(np.uint8), 'RGB').convert('RGBA')
    # Shade the lower edge for depth.
    shade = ImageChops.subtract(mask, ImageChops.offset(mask, 0, -int(w * .16)))
    shade = shade.filter(ImageFilter.GaussianBlur(w * .08)).point(lambda v: int(v * .35))
    body.paste(Image.new('RGBA', (size, size), (60, 90, 10, 255)), (0, 0), shade)
    # Glass shine along the top.
    shine = ImageChops.subtract(mask, ImageChops.offset(mask, 0, int(w * .22)))
    shine = shine.filter(ImageFilter.GaussianBlur(w * .1)).point(lambda v: int(v * .45))
    body.paste(Image.new('RGBA', (size, size), (245, 255, 215, 255)), (0, 0), shine)
    layer.paste(body, (0, 0), mask)
    return layer


def rounded(img, radius_frac, circle=False):
    size = img.size[0]
    big = size * 4
    m = Image.new('L', (big, big), 0)
    d = ImageDraw.Draw(m)
    if circle:
        d.ellipse((0, 0, big - 1, big - 1), fill=255)
    else:
        d.rounded_rectangle((0, 0, big - 1, big - 1), radius=int(big * radius_frac), fill=255)
    m = m.resize((size, size), Image.LANCZOS)
    out = Image.new('RGBA', (size, size), (0, 0, 0, 0))
    out.paste(img, (0, 0), m)
    return out


def main():
    bg = background(S)
    fg = foreground(S)
    full = Image.alpha_composite(bg, fg)
    # Legacy icons show the middle 72dp of 108dp.
    crop = int(S * 18 / 108)
    legacy = full.crop((crop, crop, S - crop, S - crop))
    dens = {'mdpi': 1, 'hdpi': 1.5, 'xhdpi': 2, 'xxhdpi': 3, 'xxxhdpi': 4}
    for name, k in dens.items():
        d = os.path.join(OUT, 'mipmap-' + name)
        os.makedirs(d, exist_ok=True)
        n108, n48 = round(108 * k), round(48 * k)
        fg.resize((n108, n108), Image.LANCZOS).save(os.path.join(d, 'ic_launcher_foreground.png'))
        bg.resize((n108, n108), Image.LANCZOS).save(os.path.join(d, 'ic_launcher_background.png'))
        l = legacy.resize((n48, n48), Image.LANCZOS)
        rounded(l, .22).save(os.path.join(d, 'ic_launcher.png'))
        rounded(l, 0, circle=True).save(os.path.join(d, 'ic_launcher_round.png'))
    d = os.path.join(OUT, 'mipmap-anydpi-v26')
    os.makedirs(d, exist_ok=True)
    xml = ('<?xml version="1.0" encoding="utf-8"?>\n'
           '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
           '  <background android:drawable="@mipmap/ic_launcher_background"/>\n'
           '  <foreground android:drawable="@mipmap/ic_launcher_foreground"/>\n'
           '  <monochrome android:drawable="@mipmap/ic_launcher_foreground"/>\n'
           '</adaptive-icon>\n')
    for f in ('ic_launcher.xml', 'ic_launcher_round.xml'):
        open(os.path.join(d, f), 'w').write(xml)
    # Preview of how a launcher shows it (circle and squircle).
    prev = Image.new('RGBA', (560, 280), (40, 40, 40, 255))
    prev.alpha_composite(rounded(legacy.resize((240, 240), Image.LANCZOS), 0, True), (20, 20))
    prev.alpha_composite(rounded(legacy.resize((240, 240), Image.LANCZOS), .3), (300, 20))
    prev.save(os.path.join(HERE, 'android-preview.png'))


if __name__ == '__main__':
    main()
