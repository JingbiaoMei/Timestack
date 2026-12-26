#!/usr/bin/env python3
"""Draws the simulated photos behind the README's demo pictures (needs numpy and Pillow).

    scripts/demo_frames.py night  [--frames 120] [--size 1600x900] [--out output/demo/night]
    scripts/demo_frames.py square [--frames 30]  [--size 1600x900] [--out output/demo/square]
    scripts/demo_frames.py valley [--frames 5]   [--size 1600x900] [--out output/demo/valley]

night: stars turning over hills, and cars on a road. square: people walking over a square by day.
valley: a low sun over mountains and a meadow in the shade, at different exposures and by hand.
Every frame has its own noise, like a photo. The same frames come out every time.
"""

import argparse
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter
from PIL.TiffImagePlugin import IFDRational

SS = 2  # drawn this many times larger, then scaled down, for smooth edges


def splat(img, xs, ys, colours, sigma):
    """Adds soft dots to a linear-light image."""
    h, w, _ = img.shape
    r = int(np.ceil(sigma * 3))
    for x, y, c in zip(xs, ys, colours):
        x0, y0 = int(np.floor(x)) - r, int(np.floor(y)) - r
        if x0 < 0 or y0 < 0 or x0 + 2 * r + 1 >= w or y0 + 2 * r + 1 >= h:
            continue
        gx = np.exp(-((np.arange(x0, x0 + 2 * r + 1) - x) ** 2) / (2 * sigma**2))
        gy = np.exp(-((np.arange(y0, y0 + 2 * r + 1) - y) ** 2) / (2 * sigma**2))
        img[y0 : y0 + 2 * r + 1, x0 : x0 + 2 * r + 1] += (gy[:, None] * gx[None, :])[..., None] * c


def finish(linear, noise, rng, path, quality):
    linear = linear + rng.normal(0, 1, linear.shape) * np.sqrt(np.maximum(linear, 0) * noise + noise**2)
    out = np.clip(linear, 0, 1) ** (1 / 2.2)
    Image.fromarray((out * 255 + 0.5).astype(np.uint8)).save(path, quality=quality, subsampling=0 if quality >= 90 else 2)


def ridge(w, base, height, seed):
    rng = np.random.default_rng(seed)
    x = np.linspace(0, 1, w)
    y = sum(np.sin(x * f * 2 * np.pi + rng.uniform(0, 6.28)) * a for f, a in ((0.8, 1), (1.9, 0.5), (4.3, 0.2), (9.7, 0.07), (31, 0.018)))
    return base - height * (y - y.min()) / (y.max() - y.min())


def night(args):
    i, n, w, h, out, quality = args
    fixed = np.random.default_rng(7)
    yy = np.linspace(0, 1, h)[:, None, None]
    img = np.array([0.004, 0.007, 0.020]) * (1 - yy) + np.array([0.030, 0.030, 0.045]) * yy**2 + np.zeros((h, w, 3))
    # Stars turn about the pole, 30 degrees over the sequence. Each photo's exposure lasts until the
    # next one's, so a star draws a short arc.
    step = np.radians(30 / n)
    count = 2600
    px, py = w * 0.36, h * 0.42
    radius = np.sqrt(fixed.uniform(0, 1, count)) * np.hypot(w, h) * 0.85
    angle = fixed.uniform(0, 2 * np.pi, count) - i * step
    bright = 0.10 * fixed.pareto(1.15, count).clip(0, 14) + 0.05
    tint = np.array([[1.0, 0.82, 0.62], [1, 1, 1], [0.70, 0.82, 1.0]])[fixed.choice(3, count, p=[0.3, 0.35, 0.35])]
    sigma = w / 1600 * 0.95
    dots = np.maximum(np.ceil(radius * step / (1.2 * sigma)), 1).astype(int)
    # Dots this close together add up: each is fainter, for the same brightness along the arc.
    apart = radius * step / dots
    level = np.where(dots > 1, apart / (sigma * np.sqrt(2 * np.pi)), 1)
    which = np.repeat(np.arange(count), dots)
    along = np.concatenate([np.arange(d) / d for d in dots])
    a = angle[which] - along * step
    splat(img, px + radius[which] * np.cos(a), py + radius[which] * np.sin(a), (tint * (bright * level)[:, None])[which], sigma)
    # Hills, the nearer the darker.
    rows = np.arange(h)[:, None]
    for base, height, colour, seed in ((0.80, 0.20, (0.010, 0.013, 0.024), 3), (0.90, 0.12, (0.0045, 0.006, 0.011), 5)):
        img[rows > ridge(w, base * h, height * h, seed)[None, :]] = colour
    img[rows[:, 0] > h * 0.93] = (0.006, 0.006, 0.008)
    # Cars on the road at the bottom: white lights one way, red the other.
    span = w * 1.25
    for lane, colour, speed, phase in ((0.952, (1.0, 0.90, 0.65), 1, 0.0), (0.952, (1.0, 0.90, 0.65), 1, 0.47), (0.972, (1.0, 0.05, 0.03), -1, 0.2), (0.972, (1.0, 0.05, 0.03), -1, 0.75)):
        # Each photo's exposure lasts long enough for a car's lights to draw a short line.
        x = ((phase + speed * i * 0.031) % 1) * span - w * 0.125
        along = np.arange(0, w * 0.040, w / 1600 * 2)
        splat(img, x + speed * along, np.full(along.size, h * lane), [np.array(colour) * 0.34] * along.size, w / 1600 * 2.0)
    finish(img, 0.0013, np.random.default_rng(1000 + i), Path(out) / f"night_{i + 1:04d}.jpg", quality)


def square(args):
    i, n, w, h, out, quality = args
    W, H = w * SS, h * SS
    im = Image.new("RGB", (W, H))
    d = ImageDraw.Draw(im)
    horizon = 0.66
    for y in range(H):
        t = min(y / (H * horizon), 1)
        d.line([(0, y), (W, y)], tuple(int(a + (b - a) * t) for a, b in zip((92, 140, 196), (228, 218, 200))))
    d.rectangle([0, H * horizon, W, H], (178, 168, 152))
    for k in range(-14, 15):  # paving
        d.line([(W / 2 + k * W * 0.035, H * horizon), (W / 2 + k * W * 0.16, H)], (160, 150, 135), SS)
    for k in range(1, 9):
        y = H * (horizon + (1 - horizon) * (k / 8) ** 1.8)
        d.line([(0, y), (W, y)], (160, 150, 135), SS)
    # Town houses, and a gate with a clock tower.
    fixed = np.random.default_rng(11)
    x = 0.0
    while x < W:
        bw, top = W * fixed.uniform(0.07, 0.11), H * fixed.uniform(0.30, 0.42)
        colour = [(196, 164, 132), (182, 120, 98), (206, 190, 160), (164, 152, 146)][fixed.integers(4)]
        d.rectangle([x, top, x + bw, H * horizon], colour)
        d.polygon([(x - 2, top), (x + bw / 2, top - H * 0.055), (x + bw + 2, top)], (112, 74, 66))
        for r in range(4):
            for c in range(3):
                wx, wy = x + bw * (0.16 + c * 0.27), top + H * (0.025 + r * 0.065)
                if wy + H * 0.035 < H * horizon:
                    d.rectangle([wx, wy, wx + bw * 0.14, wy + H * 0.035], (74, 84, 100))
        x += bw
    d.rectangle([W * 0.41, H * 0.27, W * 0.59, H * horizon], (214, 196, 166))
    d.rectangle([W * 0.465, H * 0.10, W * 0.535, H * 0.28], (222, 206, 178))
    d.polygon([(W * 0.458, H * 0.10), (W * 0.5, H * 0.02), (W * 0.542, H * 0.10)], (86, 112, 104))
    d.ellipse([W * 0.5 - H * 0.026, H * 0.155 - H * 0.026, W * 0.5 + H * 0.026, H * 0.155 + H * 0.026], (246, 242, 230), (70, 60, 50), 2 * SS)
    d.rectangle([W * 0.47, H * 0.47, W * 0.53, H * horizon], (120, 128, 138))
    d.pieslice([W * 0.47, H * 0.47 - W * 0.03, W * 0.53, H * 0.47 + W * 0.03], 180, 360, (120, 128, 138))
    # People walk across at their own pace, nearer ones larger and lower.
    walkers = np.random.default_rng(23)
    people = []
    for k in range(15):
        depth = 0.06 + 0.94 * (k + walkers.uniform(0, 1)) / 15
        people.append((depth, walkers.uniform(0, 1), walkers.choice([-1, 1]) * walkers.uniform(0.035, 0.075), walkers.integers(30, 200, 3), walkers.integers(25, 80, 3), walkers.uniform(0, 6)))
    for depth, start, speed, coat, legs, phase in sorted(people, key=lambda p: p[0]):
        px = ((start + speed * i) % 1.2 - 0.1) * W
        foot, tall = H * (horizon + 0.02 + depth * 0.27), H * (0.055 + depth * 0.20)
        s = tall / 10
        swing = np.sin(i * 1.7 + phase) * s * 1.1
        d.ellipse([px - 3 * s, foot - 0.4 * s, px + 3 * s, foot + 0.5 * s], (150, 141, 127))
        for side in (-1, 1):
            d.line([(px, foot - 4.6 * s), (px + side * swing, foot)], tuple(int(v) for v in legs), max(int(s * 1.1), 1))
        d.rounded_rectangle([px - 1.5 * s, foot - 8.4 * s, px + 1.5 * s, foot - 4 * s], s, tuple(int(v) for v in coat))
        d.ellipse([px - 0.85 * s, foot - 10 * s, px + 0.85 * s, foot - 8.3 * s], (206, 164, 136))
    im = im.filter(ImageFilter.GaussianBlur(SS * 0.5)).resize((w, h), Image.LANCZOS)
    linear = (np.asarray(im, np.float64) / 255) ** 2.2
    finish(linear, 0.0022, np.random.default_rng(5000 + i), Path(out) / f"square_{i + 1:04d}.jpg", quality)


# The exposures of a set (stops), in the order cameras shoot them.
BRACKET = [0, -1.7, 1.7, -3.3, 3.3]


def valley_light(w, h):
    """The view, in linear light where 1 is as bright as a photo at exposure 0 can show."""
    rng = np.random.default_rng(31)

    def cloud(rows, columns):
        return np.asarray(Image.fromarray(rng.normal(0, 1, (rows, columns)).astype(np.float32), "F").resize((w, h), Image.BICUBIC))

    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    far = np.hypot(x - 0.30 * w, y - 0.20 * h) / h
    t = np.clip(y / (0.62 * h), 0, 1)[..., None]
    light = np.array([0.16, 0.32, 0.68]) * (1 - t) + np.array([0.85, 0.62, 0.45]) * t
    light = light + np.array([1.0, 0.88, 0.70]) * (0.045 / (far + 0.02) ** 1.6)[..., None]
    light *= (1 + 0.45 * np.clip(cloud(26, 6) + 0.6 * cloud(50, 14) - 0.3, 0, 1.5))[..., None]
    light[far < 0.032] = 60
    # Mountains, each range nearer and darker than the one before; the far ones have snow on their tops.
    column = np.arange(w)
    along = np.linspace(0, 1, w)
    for base, height, peaks, seed, colour in ((0.62, 0.34, 5, 4, (0.17, 0.19, 0.29)), (0.70, 0.19, 7, 9, (0.050, 0.062, 0.085)), (0.775, 0.09, 4, 2, (0.016, 0.024, 0.020))):
        shape = np.random.default_rng(seed)
        corners = np.linspace(-0.05, 1.05, 4 * peaks)
        corners[1:-1] += shape.uniform(-0.35, 0.35, len(corners) - 2) / len(corners)
        heights = shape.uniform(0.45, 1, len(corners)) * np.tile([1.0, 0.5], 2 * peaks)
        top = (base - height * np.interp(along, corners, heights)) * h - shape.normal(0, 0.0012, w).cumsum() * h * 0.35
        depth = (y - top[column]) / h
        inside = depth > 0
        # Slopes turned to the sun are lighter.
        side = np.where(np.gradient(np.interp(along, corners, heights)) > 0, 0.72, 1.25)[column]
        shade = np.array(colour) * (side * (1 + 0.8 * depth))[..., None]
        if height > 0.3:
            snow = depth < 0.075 + 0.05 * np.sin(x / w * 190) * np.sin(x / w * 67 + 1)
            shade = np.where(snow[..., None], np.array([0.62, 0.60, 0.66]) * side[..., None], shade)
        light[inside] = shade[inside]
    # The meadow, and on it firs, stones and flowers, smaller further away.
    meadow = y > (0.775 - 0.012 * np.sin(x / w * 5)) * h
    light[meadow] = (np.array([0.020, 0.032, 0.009]) * (1 + 0.35 * cloud(40, 40) + 0.25 * cloud(120, 160))[..., None].clip(0.3))[meadow]
    drawn, mask = Image.new("RGB", (w, h)), Image.new("L", (w, h))
    d, m = ImageDraw.Draw(drawn), ImageDraw.Draw(mask)
    kinds = rng.choice(3, 330, p=[0.05, 0.20, 0.75])
    things = [(0.785 + 0.22 * rng.uniform() ** 1.2, rng.uniform(0, 1), k, rng.uniform(0.7, 1.3), rng.integers(3)) for k in kinds]
    # Two groups of firs frame the view.
    things += [(rng.uniform(0.80, 0.95), side + rng.normal(0, 0.045), 0, rng.uniform(1.0, 1.5), 0) for side in (0.06, 0.93) for _ in range(9)]
    for foot, across, kind, size, tint in sorted(things):
        px, py, s = across * w, foot * h, h * (0.05 + 0.55 * (foot - 0.775)) * size
        if kind == 0:
            for k in range(5):
                top, wide = py - s * (2.0 - 0.36 * k), s * (0.13 + 0.085 * k)
                for x0, shade in ((-wide, 0.75), (wide, 1.15)):
                    shape = [(px, top), (px + x0, top + s * 0.58), (px, top + s * 0.50)]
                    d.polygon(shape, tuple(int(v * shade * (0.8 + 0.08 * k)) for v in (44, 74, 50)))
                    m.polygon(shape, 255)
        else:
            rx, ry = (s * 0.30, s * 0.17) if kind == 1 else (s * 0.05, s * 0.05)
            box = [px - rx, py - ry, px + rx, py + ry]
            d.ellipse(box, (104, 104, 112) if kind == 1 else [(226, 84, 66), (232, 206, 80), (216, 216, 228)][tint])
            m.ellipse(box, 255)
            if kind == 1:
                d.ellipse([px - rx * 0.8, py - ry * 0.95, px + rx * 0.5, py + ry * 0.1], (134, 134, 140))
    on = np.asarray(mask) > 0
    light[on] = (np.asarray(drawn, np.float64)[on] / 255) ** 2.2 * 0.16
    return light


def valley(args):
    i, n, w, h, out, quality = args
    # Drawn larger than the photo, so that there is something past its edges when the hand moves.
    edge = 40 * SS
    W, H = w * SS, h * SS
    light = valley_light(W + 2 * edge, H + 2 * edge)
    stops = BRACKET[i % len(BRACKET)]
    # The hand moves a little between the photos.
    hand = np.random.default_rng(900 + i)
    dx, dy = hand.uniform(-0.010, 0.010, 2) * W * (i > 0)
    a = np.radians(hand.uniform(-0.5, 0.5)) * (i > 0)
    c, s = np.cos(a), np.sin(a)
    move = (c, -s, W / 2 - c * W / 2 + s * H / 2 + dx, s, c, H / 2 - s * W / 2 - c * H / 2 + dy)
    onto = (c, -s, move[2] + edge, s, c, move[5] + edge)
    planes = [np.asarray(Image.fromarray(light[..., k].astype(np.float32), "F").transform((W, H), Image.AFFINE, onto, Image.BILINEAR)) for k in range(3)]
    moved = np.stack(planes, -1).reshape(h, SS, w, SS, 3).mean((1, 3))
    path = Path(out) / f"valley_{i + 1:04d}.jpg"
    finish(moved * 2.0**stops, 0.0015, np.random.default_rng(7000 + i), path, quality)
    # What tells the exposures apart, as a camera writes it.
    exif = Image.Exif()
    exif.get_ifd(0x8769).update({0x829A: IFDRational(round(2**stops * 1000), 100_000), 0x829D: IFDRational(8), 0x8827: 100, 0x9003: f"2026:10:20 17:05:{i:02d}"})
    im = Image.open(path)
    im.save(path, quality="keep", exif=exif)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("scene", choices=["night", "square", "valley"])
    p.add_argument("--frames", type=int)
    p.add_argument("--size", default="1600x900")
    p.add_argument("--quality", type=int, default=90, help="of the JPEGs")
    p.add_argument("--out")
    a = p.parse_args()
    n = a.frames or {"night": 120, "square": 30, "valley": len(BRACKET)}[a.scene]
    w, h = map(int, a.size.split("x"))
    out = Path(a.out or f"output/demo/{a.scene}")
    out.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(6) as pool:
        list(pool.map({"night": night, "square": square, "valley": valley}[a.scene], [(i, n, w, h, str(out), a.quality) for i in range(n)]))
    print(f"{n} frames in {out}")


if __name__ == "__main__":
    main()
