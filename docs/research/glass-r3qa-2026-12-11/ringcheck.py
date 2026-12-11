#!/usr/bin/env python3
"""Is this frame safe to keep? Reads the ring of MY OWN synthetic backdrop
around the probe window and proves the field is mine, not the user's screen.

CLAUDE.md, paid for by five capture incidents: a snapshot of a program that
shows through itself contains foreign pixels by default. The mechanical stack
gate in the probe refuses any foreign window in the rect; this is the second,
pixel-level proof, and it is only valid for the probe's synthetic backdrop
(where the field is known to be mine), never for a product window.

Two metrics, calibrated on the PIXELS of the produced file (the backdrop is
written in sRGB, the capture lands in the display's P3 space, so nominal code
colours never appear in the file - T3):
  - flat coverage: the six most common quantized ring colours cover >= 98% of
    ring pixels (a flat field plus hairlines quantizes to a handful of bins);
  - rowvar: std of per-row mean luminance over the ring > 8 (the hairline every
    8 pt makes rows alternate; a real screen's smooth content does not).
The original glass probe measured 0.9994 / 42.53 on synthetic, 0.9569 / 4.07 on
a real screen. Thresholds below are the originals (0.98, 8).

--selftest proves the check is sensitive WITHOUT capturing anything real: a
synthetic my-field ring must PASS, a synthetic foreign-screen image must FAIL.
"""
import sys
import numpy as np
from PIL import Image

FLAT_MIN = 0.98
ROWVAR_MIN = 8.0
SCALE_FALLBACK = 2.0


def load(path):
    return np.asarray(Image.open(path).convert("RGB")).astype(np.float64)


def lum(rgb):
    c = rgb / 255.0
    l = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    return 0.2126 * l[..., 0] + 0.7152 * l[..., 1] + 0.0722 * l[..., 2]


def ring_mask(shape, rect):
    """Pixels of the capture that lie OUTSIDE the window box (the ring)."""
    cx, cy, cw, wh, wx, wy, ww, hh, scale = rect
    H, W = shape[:2]
    x0 = int(round((wx - cx) * scale)); y0 = int(round((wy - cy) * scale))
    x1 = int(round((wx - cx + ww) * scale)); y1 = int(round((wy - cy + hh) * scale))
    x0 = max(0, min(W, x0)); x1 = max(0, min(W, x1))
    y0 = max(0, min(H, y0)); y1 = max(0, min(H, y1))
    m = np.ones((H, W), dtype=bool)
    m[y0:y1, x0:x1] = False
    return m


def metrics(img, mask):
    px = img[mask]
    if len(px) == 0:
        return 0.0, 0.0, 0
    q = (px.astype(np.uint32) >> 3)
    keys = q[:, 0] * 65536 + q[:, 1] * 256 + q[:, 2]
    _, counts = np.unique(keys, return_counts=True)
    top6 = np.sort(counts)[-6:].sum()
    flat = float(top6) / len(px)
    # per-row mean brightness in BYTE scale (0..255) over ring pixels only -
    # the original 42.53 / 4.07 figures are bytes, not normalized luminance.
    gray = img.mean(axis=2)
    rows = []
    for y in range(img.shape[0]):
        r = mask[y]
        if r.any():
            rows.append(gray[y][r].mean())
    rowvar = float(np.std(rows)) if len(rows) > 1 else 0.0
    return flat, rowvar, len(px)


def read_rect(png_path):
    side = png_path[:-4] + ".rect"
    with open(side) as f:
        vals = [float(v) for v in f.read().split()]
    return vals


def check(png_path, verbose=True):
    img = load(png_path)
    rect = read_rect(png_path)
    mask = ring_mask(img.shape, rect)
    flat, rowvar, n = metrics(img, mask)
    ok = flat >= FLAT_MIN and rowvar > ROWVAR_MIN and n > 0
    if verbose:
        print(f"{png_path}: ring_px={n} flat={flat:.4f} rowvar={rowvar:.2f} "
              f"-> {'PASS' if ok else 'FAIL'}")
    return ok


def selftest():
    """Synthetic positive + negative control. No real screen is touched."""
    scale = 2.0
    # real probe geometry: window 900x560 pt + 40 pt ring = 980x640 pt capture
    wx, wy, ww, hh = 40, 40, 900, 560
    cw, wh = ww + 80, hh + 80
    W, H = int(cw * scale), int(wh * scale)
    rect = [0, 0, cw, wh, wx, wy, ww, hh, scale]
    mask = ring_mask((H, W, 3), rect)

    # my-field: flat grey + a black hairline every 16 px (8 pt @2x)
    good = np.full((H, W, 3), 40.0)
    for y in range(0, H, 16):
        good[y:y + 2, :] = 0.0
    # foreign-screen: smooth multi-colour gradient + noise, no hairlines
    yy, xx = np.mgrid[0:H, 0:W]
    bad = np.stack([
        120 + 80 * np.sin(xx / 90.0) + 30 * np.cos(yy / 70.0),
        90 + 70 * np.cos(xx / 110.0 + 1.0),
        140 + 60 * np.sin(yy / 80.0 + 2.0),
    ], axis=-1)
    bad += np.random.default_rng(7).normal(0, 12, bad.shape)
    bad = np.clip(bad, 0, 255)

    gf, gr, _ = metrics(good, mask)
    bf, br, _ = metrics(bad, mask)
    good_ok = gf >= FLAT_MIN and gr > ROWVAR_MIN
    bad_ok = bf >= FLAT_MIN and br > ROWVAR_MIN
    print(f"SELFTEST my-field : flat={gf:.4f} rowvar={gr:.2f} -> {'PASS' if good_ok else 'FAIL'} (want PASS)")
    print(f"SELFTEST foreign  : flat={bf:.4f} rowvar={br:.2f} -> {'PASS' if bad_ok else 'FAIL'} (want FAIL)")
    return good_ok and not bad_ok


if __name__ == "__main__":
    args = sys.argv[1:]
    if "--selftest" in args:
        sys.exit(0 if selftest() else 1)
    if not args:
        print("usage: ringcheck.py frame.png [...] | --selftest")
        sys.exit(2)
    allok = True
    for p in args:
        allok = check(p) and allok
    sys.exit(0 if allok else 1)
