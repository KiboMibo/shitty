#!/usr/bin/env python3
"""Reads the focus-scene frames: what the backdrop did when focus left.

Regions are in WINDOW points, top-left origin, mapped into the capture through
the .rect sidecar (the capture carries a 40 pt ring of my own backdrop). All
absolute colours are read from sRGB-converted frames (sips --matchTo; T6: the
capture lands in the display's P3 space and nominal bytes never appear). Diffs
between frames of the same field are valid in either space.

  interior  - plain terminal-over-glass, right of the text bars: mean luminance,
              mean bytes, per-row luminance std (rowvar). A focus-driven dim or
              tint moves the mean; a blur change moves rowvar.
  bar       - the opaque white "text" bar against the surface just below it:
              WCAG contrast. Text staying sharp means this stays put.
  diff      - focused vs unkey vs inactive vs refocused: max byte delta, share
              of pixels over a 2-byte noise floor, mean delta.
  flicker   - max consecutive-frame delta inside each post-focus-loss burst; a
              transient dim that settles would show here and not in the endpoint.

The positive control (blur-follows) MUST move on focus loss or the harness is
blind; blur-active (the product) must not; glass is the question.
"""
import sys
import os
import glob
import numpy as np
from PIL import Image

# window-local point regions (top-left origin)
INTERIOR = (380, 860, 60, 500)
BAR = (40, 280, 100, 112)
SURF = (40, 280, 122, 134)


def load(path):
    return np.asarray(Image.open(path).convert("RGB")).astype(np.float64)


def lin(c):
    c = c / 255.0
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def lum(rgb):
    l = lin(rgb)
    return 0.2126 * l[..., 0] + 0.7152 * l[..., 1] + 0.0722 * l[..., 2]


def rect_of(png):
    side = png[:-4] + ".rect"
    if not os.path.exists(side):
        # srgb frames keep the sidecar next to the original; fall back to out/
        return None
    with open(side) as f:
        return [float(v) for v in f.read().split()]


def region(img, rect, box):
    cx, cy, cw, wh, wx, wy, ww, hh, scale = rect
    x0, x1, y0, y1 = box
    # window-local point -> capture pixel
    px0 = int(round((wx - cx + x0) * scale)); px1 = int(round((wx - cx + x1) * scale))
    py0 = int(round((wy - cy + y0) * scale)); py1 = int(round((wy - cy + y1) * scale))
    return img[py0:py1, px0:px1]


def stats(img, rect):
    inter = region(img, rect, INTERIOR)
    bar = region(img, rect, BAR)
    surf = region(img, rect, SURF)
    Yi = lum(inter)
    rowvar = float(Yi.mean(axis=1).std())
    Ybar = float(lum(bar).mean()); Ysurf = float(lum(surf).mean())
    hi, lo = max(Ybar, Ysurf), min(Ybar, Ysurf)
    contrast = (hi + 0.05) / (lo + 0.05)
    return {
        "Y": float(Yi.mean()),
        "bytes": [round(float(v), 1) for v in inter.reshape(-1, 3).mean(axis=0)],
        "rowvar": rowvar,
        "bar_contrast": contrast,
    }


def diff(a, b, rect):
    ra = region(a, rect, INTERIOR); rb = region(b, rect, INTERIOR)
    d = np.abs(ra - rb).max(axis=2)
    return {
        "max": float(d.max()),
        "frac>2": float((d > 2).mean()),
        "mean": float(d.mean()),
    }


def find(srgb, out, name):
    p = os.path.join(srgb, name + ".png")
    if not os.path.exists(p):
        return None, None
    img = load(p)
    rect = rect_of(p)
    if rect is None:
        rect = rect_of(os.path.join(out, name + ".png"))
    return img, rect


def main():
    srgb, out, tag = sys.argv[1], sys.argv[2], sys.argv[3]
    names = ["1-focused", "3-unkey", "5-inactive", "6-refocused"]
    frames = {}
    for n in names:
        img, rect = find(srgb, out, f"{tag}-{n}")
        if img is None:
            print(f"MISSING {tag}-{n}")
            continue
        frames[n] = (img, rect)
        s = stats(img, rect)
        print(f"{tag}-{n:12s} Y={s['Y']:.4f} bytes={s['bytes']} rowvar={s['rowvar']:.2f} "
              f"bar_contrast={s['bar_contrast']:.2f}")
    print("--- diffs (interior) ---")
    pairs = [("1-focused", "3-unkey"), ("1-focused", "5-inactive"),
             ("3-unkey", "5-inactive"), ("1-focused", "6-refocused")]
    for a, b in pairs:
        if a in frames and b in frames:
            d = diff(frames[a][0], frames[b][0], frames[a][1])
            print(f"{a} -> {b}: max={d['max']:.0f} frac>2={d['frac>2']:.4f} mean={d['mean']:.2f}")
    print("--- flicker (max consecutive delta in burst) ---")
    for level, prefix in [("unkey", "2-unkey-b"), ("inactive", "4-inactive-b")]:
        burst = []
        for i in range(6):
            img, rect = find(srgb, out, f"{tag}-{prefix}{i}")
            if img is not None:
                burst.append((img, rect))
        if len(burst) >= 2:
            mx = 0.0
            for i in range(len(burst) - 1):
                d = diff(burst[i][0], burst[i + 1][0], burst[i][1])
                mx = max(mx, d["max"])
            # also first burst frame vs the focused endpoint
            if "1-focused" in frames:
                d0 = diff(frames["1-focused"][0], burst[0][0], frames["1-focused"][1])
                print(f"{level}: frames={len(burst)} max_consecutive={mx:.0f} focused->b0_max={d0['max']:.0f}")
            else:
                print(f"{level}: frames={len(burst)} max_consecutive={mx:.0f}")


if __name__ == "__main__":
    main()
