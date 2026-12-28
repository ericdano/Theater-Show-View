"""Draws the Theater Show View icon (1024x1024 PNG): TheaterTalk's icon (stage
curtains framing a speech bubble with a voice waveform, see TheaterTalk's
scripts/make-theatertalk-icon.py) with glasses, for watching the show too.

Run: python3 scripts/make-icon.py [out.png] [below|perched]
"""
import math, sys
from PIL import Image, ImageDraw, ImageFilter

S = 1024
out = sys.argv[1] if len(sys.argv) > 1 else "branding/theatershowview-icon.png"
layout = sys.argv[2] if len(sys.argv) > 2 else "perched"

CREAM = (250, 246, 238)
GOLD = (206, 150, 40)

img = Image.new("RGB", (S, S))
px = img.load()
top, bottom = (34, 22, 48), (12, 8, 20)  # dark stage
for y in range(S):
    t = y / (S - 1)
    c = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3))
    for x in range(S):
        px[x, y] = c
d = ImageDraw.Draw(img)

# Spotlight on the stage.
glow = Image.new("L", (S, S), 0)
ImageDraw.Draw(glow).ellipse((170, 250, 854, 900), fill=120)
glow = glow.filter(ImageFilter.GaussianBlur(120))
img = Image.composite(Image.new("RGB", (S, S), (120, 70, 60)), img, glow)
d = ImageDraw.Draw(img)

# Curtains: folds drawn as vertical bands, inner edge swept back.
def curtain(left):
    for i in reversed(range(14)):
        x0 = i * 20
        shade = 0.55 + 0.45 * (0.5 + 0.5 * math.cos(i * 1.3))
        col = (int(178 * shade), int(24 * shade), int(42 * shade))
        pts = []
        for y in range(0, S + 1, 16):
            t = y / S
            sweep = 230 * (t ** 1.6)
            x = x0 + 40 + sweep * (1 - i / 14)
            pts.append((x, y))
        pts = [(0, 0)] + pts + [(0, S)]
        if not left:
            pts = [(S - x, y) for x, y in pts]
        d.polygon(pts, fill=col)
curtain(True)
curtain(False)
# Valance across the top.
d.rectangle((0, 0, S, 120), fill=(150, 18, 34))
for i in range(9):
    cx = i * 128 + 64
    d.ellipse((cx - 70, 70, cx + 70, 170), fill=(150, 18, 34))
d.rectangle((0, 108, S, 116), fill=(222, 178, 82))

# Speech bubble with the waveform (TheaterTalk's, at 500 x 350), scaled
# about its centre: smaller when the glasses sit on top of it.
if layout == "perched":
    k, bcx, bcy = 0.74, S / 2, 655
else:
    k, bcx, bcy = 1.0, S / 2, 475
def at(x, y):
    """TheaterTalk's bubble coordinates (centre 512, 515) to this one's."""
    return bcx + (x - 512) * k, bcy + (y - 515) * k
bx0, by0 = at(262, 340)
bx1, by1 = at(762, 690)
d.rounded_rectangle((bx0, by0, bx1, by1), radius=110 * k, fill=CREAM)
d.polygon([at(380, 680), at(330, 800), at(470, 688)], fill=CREAM)
bars = [0.35, 0.65, 1.0, 0.75, 0.45]
bw, gap = 46 * k, 30 * k
total = len(bars) * bw + (len(bars) - 1) * gap
x = (bx0 + bx1) / 2 - total / 2
cy = (by0 + by1) / 2
for h in bars:
    hh = 220 * k * h
    d.rounded_rectangle((x, cy - hh / 2, x + bw, cy + hh / 2), radius=bw / 2, fill=GOLD)
    x += bw + gap

# Glasses in gold, like the waveform and the curtain rail, drawn 4x and
# scaled down for smooth edges.
def glasses(cx, cy, width):
    k = 4
    W = int(width * k)
    lens_w, lens_h = W * 0.40, W * 0.31
    bridge = W - 2 * lens_w
    frame = W * 0.045
    H = int(lens_h + 2 * frame + W * 0.08)
    layer = Image.new("RGBA", (W + int(2 * frame), H), (0, 0, 0, 0))
    g = ImageDraw.Draw(layer)
    oy = frame + W * 0.04
    for lx in (frame, frame + lens_w + bridge):
        box = (lx, oy, lx + lens_w, oy + lens_h)
        # Frame, dark lens, and a gold glint: lit from the stage.
        g.rounded_rectangle((box[0] - frame, box[1] - frame, box[2] + frame, box[3] + frame), radius=lens_h * 0.48, fill=GOLD)
        g.rounded_rectangle(box, radius=lens_h * 0.42, fill=(24, 18, 34))
        gx, gy = box[0] + lens_w * 0.22, box[1] + lens_h * 0.2
        g.rounded_rectangle((gx, gy, gx + lens_w * 0.16, gy + lens_h * 0.42), radius=lens_w * 0.08, fill=CREAM)
    # Bridge: an arch between the lenses.
    bx = frame + lens_w
    g.arc((bx - frame * 0.6, oy - frame * 0.2, bx + bridge + frame * 0.6, oy + lens_h * 0.75), 200, 340, fill=GOLD, width=int(frame * 1.1))
    layer = layer.resize((layer.width // k, layer.height // k), Image.LANCZOS)
    img.paste(layer, (int(cx - layer.width / 2), int(cy - layer.height / 2)), layer)

if layout == "perched":
    # Resting on the top edge of the speech bubble.
    glasses(S / 2, by0 - 58, 560)
else:
    # On the stage floor, beside the bubble's tail.
    glasses(S / 2 + 60, 845, 360)

img.save(out)
print("wrote", out)

# The Mac (and Windows) icon: the same picture in Apple's rounded square, 824
# of 1024 pixels with a soft shadow, as macOS draws app icons.
mac = out.replace(".png", "-mac.png")
k = 4
inner = 824
mask = Image.new("L", (inner * k, inner * k), 0)
ImageDraw.Draw(mask).rounded_rectangle((0, 0, inner * k - 1, inner * k - 1), radius=185 * k, fill=255)
mask = mask.resize((inner, inner), Image.LANCZOS)
canvas = Image.new("RGBA", (S, S), (0, 0, 0, 0))
shadow = Image.new("L", (S, S), 0)
off = (S - inner) // 2
shadow.paste(mask, (off, off + 12))
shadow = shadow.filter(ImageFilter.GaussianBlur(14)).point(lambda v: v * 0.45)
canvas.paste(Image.new("RGBA", (S, S), (0, 0, 0, 255)), (0, 0), shadow)
canvas.paste(img.resize((inner, inner), Image.LANCZOS), (off, off), mask)
canvas.save(mac)
print("wrote", mac)
