"""Generate the app icon in every format the builds need (run from the project root):

    python scripts/make_icons.py

Writes timelapse_studio/resources/icon.png (window icon, Linux), packaging/icon.ico (Windows)
and packaging/icon.icns (macOS). The motif: a dusk sky with a flickering measured-brightness line
and the smooth target curve drawn over it.
"""
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
S = 1024        # master size; drawn at 4x and downsampled for clean edges
K = 4


def lerp(a, b, t):
    return tuple(int(round(x + (y - x) * t)) for x, y in zip(a, b))


def make_master() -> Image.Image:
    n = S * K
    stops = [(0.0, (14, 22, 52)), (0.45, (63, 45, 112)), (0.72, (214, 98, 74)), (0.84, (247, 170, 80))]
    rows = np.zeros((n, 3), np.uint8)
    for y in range(n):
        t = y / (n - 1)
        for (t0, c0), (t1, c1) in zip(stops, stops[1:]):
            if t <= t1:
                rows[y] = lerp(c0, c1, (t - t0) / (t1 - t0) if t1 > t0 else 0)
                break
        else:
            rows[y] = stops[-1][1]
    sky = Image.fromarray(np.repeat(rows[:, None, :], n, axis=1), "RGB")
    d = ImageDraw.Draw(sky)
    horizon = int(n * 0.80)
    sun_r = int(n * 0.11)
    d.ellipse([n // 2 - sun_r, horizon - sun_r, n // 2 + sun_r, horizon + sun_r], fill=(255, 214, 140))
    # hills silhouette
    xs = np.linspace(0, 1, 200)
    hill = horizon + (np.sin(xs * 7.0) * 0.025 + np.sin(xs * 2.3 + 1) * 0.035 - 0.01) * n
    d.polygon([(0, n)] + [(x * n, y) for x, y in zip(xs, hill)] + [(n, n)], fill=(16, 18, 34))

    # curves: flickering measurement and the smooth target through it
    rng = np.random.default_rng(3)
    m = 26
    px = np.linspace(0.12, 0.88, m)
    trend = 0.30 + 0.22 * (1 / (1 + np.exp(-(px - 0.55) * 9)))
    jag = trend + rng.normal(0, 0.035, m)
    over = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    od = ImageDraw.Draw(over)

    def stroke(pts, width, fill, steps_per_px=0.5):
        """Draw a polyline with a round brush (clean joins at any size)."""
        r = width / 2
        for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
            k = max(1, int(np.hypot(x1 - x0, y1 - y0) * steps_per_px))
            for t in np.linspace(0, 1, k, endpoint=False):
                x, y = x0 + (x1 - x0) * t, y0 + (y1 - y0) * t
                od.ellipse([x - r, y - r, x + r, y + r], fill=fill)
        x, y = pts[-1]
        od.ellipse([x - r, y - r, x + r, y + r], fill=fill)

    stroke([(x * n, y * n) for x, y in zip(px, jag)], 0.016 * n, (235, 238, 255, 255))
    fx = np.linspace(0.10, 0.90, 300)
    ft = 0.30 + 0.22 * (1 / (1 + np.exp(-(fx - 0.55) * 9)))
    stroke([(x * n, y * n) for x, y in zip(fx, ft)], 0.05 * n, (110, 200, 255, 255))
    glow = over.filter(ImageFilter.GaussianBlur(n * 0.012))
    sky = Image.alpha_composite(Image.alpha_composite(sky.convert("RGBA"), glow), over)

    # rounded-square mask with a little margin (macOS-style proportions)
    mask = Image.new("L", (n, n), 0)
    pad = int(n * 0.06)
    ImageDraw.Draw(mask).rounded_rectangle([pad, pad, n - pad, n - pad], radius=int(n * 0.2), fill=255)
    out = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    out.paste(sky, (0, 0), mask)
    return out.resize((S, S), Image.Resampling.LANCZOS)


def main():
    icon = make_master()
    res = ROOT / "timelapse_studio" / "resources"
    pkg = ROOT / "packaging"
    res.mkdir(parents=True, exist_ok=True)
    pkg.mkdir(parents=True, exist_ok=True)
    icon.resize((512, 512), Image.Resampling.LANCZOS).save(res / "icon.png", optimize=True)
    icon.save(pkg / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    icon.save(pkg / "icon.icns")
    print("wrote", res / "icon.png", pkg / "icon.ico", pkg / "icon.icns")


if __name__ == "__main__":
    main()
