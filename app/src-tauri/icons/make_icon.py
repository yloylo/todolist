"""Draws the To-Do Chat app icon (macOS 26 style: squircle, Liquid Glass).

Run:  python3 make_icon.py  -> icon-1024.png
Then: npx @tauri-apps/cli icon icon-1024.png  (makes .icns, .ico, PNGs, Android)
"""
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageChops

S = 2048  # draw at 2x, scale down at the end
K = S / 1024


def px(v):
    return int(round(v * K))


def squircle_mask(size, box, n=4.4):
    """Superellipse mask, the shape of macOS app icons."""
    x0, y0, x1, y1 = box
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    rx, ry = (x1 - x0) / 2, (y1 - y0) / 2
    v = np.abs((xx - cx) / rx) ** n + np.abs((yy - cy) / ry) ** n
    # Soft edge for anti-aliasing.
    a = np.clip((1.0 - v) * rx / 2.0 + 0.5, 0, 1)
    return Image.fromarray((a * 255).astype(np.uint8), "L")


def vgrad(size, top, bottom):
    t = np.linspace(0, 1, size[1], dtype=np.float32)[:, None, None]
    top, bottom = np.array(top, np.float32), np.array(bottom, np.float32)
    arr = top + (bottom - top) * t
    arr = np.broadcast_to(arr, (size[1], size[0], len(top)))
    return Image.fromarray(arr.astype(np.uint8), "RGBA" if len(top) == 4 else "RGB")


def radial(size, center, radius, color, alpha):
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    d = np.sqrt((xx - center[0]) ** 2 + (yy - center[1]) ** 2) / radius
    a = np.clip(1 - d, 0, 1) ** 2 * alpha
    img = np.zeros((size, size, 4), np.uint8)
    img[..., :3] = color
    img[..., 3] = (a * 255).astype(np.uint8)
    return Image.fromarray(img, "RGBA")


def layer():
    return Image.new("RGBA", (S, S), (0, 0, 0, 0))


def with_mask(img, mask):
    out = img.copy()
    out.putalpha(ImageChops.multiply(img.getchannel("A"), mask))
    return out


canvas = layer()
body_box = (px(100), px(100), px(924), px(924))
body = squircle_mask(S, body_box)

# Soft shadow under the whole icon (macOS draws one too, keep it light).
sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
sh.putalpha(body.filter(ImageFilter.GaussianBlur(px(18))).point(lambda v: int(v * 0.55)))
canvas.alpha_composite(sh, (0, px(14)))

# 1. Body: deep black glass with a lime glow rising from the bottom.
bg = vgrad((S, S), (30, 33, 28, 255), (4, 4, 4, 255))
bg.alpha_composite(radial(S, (S * 0.5, S * 0.86), px(560), (198, 255, 61), 0.33))
canvas.alpha_composite(with_mask(bg, body))

# 2. Kanban columns behind the bubble: three frosted tinted cards.
cards = layer()
d = ImageDraw.Draw(cards)
cols = [((255, 159, 138), 248, 330), ((255, 226, 122), 412, 270), ((158, 235, 192), 576, 210)]
for color, x, h in cols:
    box = (px(x), px(206), px(x + 140), px(206 + h))
    m = layer()
    ImageDraw.Draw(m).rounded_rectangle(box, radius=px(36), fill=(255, 255, 255, 255))
    m = m.getchannel("A")
    lo = tuple(int(c * 0.55) for c in color)
    g = vgrad((S, S), color + (235,), lo + (200,))
    cards.alpha_composite(with_mask(g, m))
    # glass: bright rim on top, soft shine inside
    edge = m.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.GaussianBlur(px(1)))
    e = Image.new("RGBA", (S, S), (255, 255, 255, 0))
    e.putalpha(edge.point(lambda v: int(v * 0.7)))
    cards.alpha_composite(e)
canvas.alpha_composite(with_mask(cards, body))

# 3. The chat bubble: lime glass with a tail, a glow and a shine.
bubble = layer()
bd = ImageDraw.Draw(bubble)
bb = (px(214), px(388), px(810), px(808))
bd.rounded_rectangle(bb, radius=px(150), fill=(255, 255, 255, 255))
def bez(p0, p1, p2, n=24):
    return [((1 - t) ** 2 * p0[0] + 2 * (1 - t) * t * p1[0] + t * t * p2[0],
             (1 - t) ** 2 * p0[1] + 2 * (1 - t) * t * p1[1] + t * t * p2[1]) for t in (i / n for i in range(n + 1))]


# A curved tail, like a real chat bubble.
tail = bez((px(262), px(680)), (px(270), px(800)), (px(206), px(852))) + bez((px(206), px(852)), (px(330), px(842)), (px(430), px(790)))
bd.polygon(tail + [(px(430), px(700))], fill=(255, 255, 255, 255))
bmask = bubble.getchannel("A").filter(ImageFilter.GaussianBlur(px(0.8)))

glow = Image.new("RGBA", (S, S), (198, 255, 61, 0))
glow.putalpha(bmask.filter(ImageFilter.GaussianBlur(px(46))).point(lambda v: int(v * 0.55)))
canvas.alpha_composite(with_mask(glow, body), (0, px(20)))

drop = Image.new("RGBA", (S, S), (0, 0, 0, 0))
drop.putalpha(bmask.filter(ImageFilter.GaussianBlur(px(22))).point(lambda v: int(v * 0.6)))
canvas.alpha_composite(with_mask(drop, body), (0, px(26)))

fill = vgrad((S, S), (226, 255, 120, 240), (150, 214, 22, 240))
# Light comes from the top left.
fill.alpha_composite(radial(S, (S * 0.32, S * 0.38), px(420), (255, 255, 255), 0.35))
canvas.alpha_composite(with_mask(fill, bmask))

# Glass shine: a bright band along the top, and a thin rim.
band = layer()
ImageDraw.Draw(band).rounded_rectangle((px(236), px(402), px(788), px(560)), radius=px(120), fill=(255, 255, 255, 255))
band_mask = ImageChops.multiply(band.getchannel("A").filter(ImageFilter.GaussianBlur(px(10))), bmask)
shine_band = Image.new("RGBA", (S, S), (255, 255, 255, 0))
top_fade = Image.fromarray((np.clip(1 - (np.mgrid[0:S, 0:S][0] - px(402)) / px(170), 0, 1) * 110).astype(np.uint8), "L")
shine_band.putalpha(ImageChops.multiply(band_mask, top_fade))
canvas.alpha_composite(shine_band)
rim = bmask.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.GaussianBlur(px(1.2)))
rim_img = Image.new("RGBA", (S, S), (255, 255, 255, 0))
rim_img.putalpha(ImageChops.multiply(rim, Image.fromarray((np.clip(1.2 - np.mgrid[0:S, 0:S][0] / S * 1.6, 0.15, 1) * 255).astype(np.uint8), "L")))
canvas.alpha_composite(rim_img)

# 4. The check mark: thick, black, rounded.
check = layer()
cd = ImageDraw.Draw(check)
pts = [(px(372), px(602)), (px(476), px(700)), (px(664), px(496))]
w = px(64)
cd.line(pts, fill=(8, 10, 6, 255), width=w, joint="curve")
for p in (pts[0], pts[-1]):
    cd.ellipse((p[0] - w / 2, p[1] - w / 2, p[0] + w / 2, p[1] + w / 2), fill=(8, 10, 6, 255))
check = check.filter(ImageFilter.GaussianBlur(px(0.7)))
canvas.alpha_composite(check)

# 5. Body rim: bright top edge, like light on the glass edge.
edge = body.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.GaussianBlur(px(1.5)))
fade = Image.fromarray((np.clip(1.0 - np.mgrid[0:S, 0:S][0] / S * 1.4, 0.12, 1) * 200).astype(np.uint8), "L")
edge_img = Image.new("RGBA", (S, S), (255, 255, 255, 0))
edge_img.putalpha(ImageChops.multiply(edge, fade))
canvas.alpha_composite(edge_img)

canvas.resize((1024, 1024), Image.LANCZOS).save("icon-1024.png")
print("wrote icon-1024.png")
