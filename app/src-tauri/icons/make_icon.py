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
bg.alpha_composite(radial(S, (S * 0.5, S * 0.92), px(620), (198, 255, 61), 0.22))
canvas.alpha_composite(with_mask(bg, body))

# 2. The check mark: lime glass with a glow, a shadow and a shine.
pts = [(px(318), px(528)), (px(454), px(662)), (px(716), px(372))]
w = px(118)


def stroke(width):
    m = layer()
    d = ImageDraw.Draw(m)
    d.line(pts, fill=(255, 255, 255, 255), width=width, joint="curve")
    for p in (pts[0], pts[-1]):
        d.ellipse((p[0] - width / 2, p[1] - width / 2, p[0] + width / 2, p[1] + width / 2), fill=(255, 255, 255, 255))
    return m.getchannel("A").filter(ImageFilter.GaussianBlur(px(0.8)))


cmask = stroke(w)

glow = Image.new("RGBA", (S, S), (198, 255, 61, 0))
glow.putalpha(cmask.filter(ImageFilter.GaussianBlur(px(60))).point(lambda v: int(v * 0.7)))
canvas.alpha_composite(with_mask(glow, body), (0, px(16)))

drop = Image.new("RGBA", (S, S), (0, 0, 0, 0))
drop.putalpha(cmask.filter(ImageFilter.GaussianBlur(px(16))).point(lambda v: int(v * 0.7)))
canvas.alpha_composite(with_mask(drop, body), (0, px(22)))

fill = vgrad((S, S), (232, 255, 140, 255), (150, 214, 22, 255))
fill.alpha_composite(radial(S, (S * 0.36, S * 0.40), px(380), (255, 255, 255), 0.30))
canvas.alpha_composite(with_mask(fill, cmask))

# Shine: the upper half of a thinner stroke, moved up a little.
inner = stroke(int(w * 0.42))
top_fade = Image.fromarray((np.clip(1 - (np.mgrid[0:S, 0:S][0] - px(360)) / px(320), 0, 1) * 120).astype(np.uint8), "L")
shine = Image.new("RGBA", (S, S), (255, 255, 255, 0))
shine.putalpha(ImageChops.multiply(ImageChops.multiply(inner.filter(ImageFilter.GaussianBlur(px(6))), top_fade), cmask))
canvas.alpha_composite(shine, (0, -px(14)))

rim = cmask.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.GaussianBlur(px(1.2)))
rim_img = Image.new("RGBA", (S, S), (255, 255, 255, 0))
rim_img.putalpha(ImageChops.multiply(rim, Image.fromarray((np.clip(1.3 - np.mgrid[0:S, 0:S][0] / S * 1.6, 0.1, 1) * 255).astype(np.uint8), "L")))
canvas.alpha_composite(rim_img)

# 5. Body rim: bright top edge, like light on the glass edge.
edge = body.filter(ImageFilter.FIND_EDGES).filter(ImageFilter.GaussianBlur(px(1.5)))
fade = Image.fromarray((np.clip(1.0 - np.mgrid[0:S, 0:S][0] / S * 1.4, 0.12, 1) * 200).astype(np.uint8), "L")
edge_img = Image.new("RGBA", (S, S), (255, 255, 255, 0))
edge_img.putalpha(ImageChops.multiply(edge, fade))
canvas.alpha_composite(edge_img)

canvas.resize((1024, 1024), Image.LANCZOS).save("icon-1024.png")
print("wrote icon-1024.png")
