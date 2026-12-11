#!/usr/bin/env python3
"""Reads the R3-qa probe frames on the CURRENT master's two chrome paths.

Method, paid for by T5/T6/T10 (CLAUDE.md):
  - every frame is converted to sRGB first (sips --matchTo; the capture lands
    in the display's P3 space and nominal code colours never appear in it);
  - an element seen through glass is measured on TWO fields far apart in
    brightness, and the worst number is taken;
  - every element colour is DIFFERENTIAL against a control frame without the
    element, never between two places of one striped frame; the first row of
    each differential table is the control against itself and must be zero.

Regions are window points, top-left origin, scale 2. Row 0 (y 6..42) carries
the active pill; rows 1+ are plain strip. Titles are short ("zsh", "vim"...)
so x >= 100 is text-free; the grid's "text" bars sit at y >= 460, outside the
measured rows. The seam column is x = 219 (the 1 px line's NSMaxX(bounds)-1).
"""
import sys, json
import numpy as np
from PIL import Image

SCALE = 2
FG = (205 / 255, 214 / 255, 244 / 255)   # Catppuccin Mocha fg, the active title

PILL = (100, 208, 9, 39)        # inside row 0's pill (6..214 x 7..41), clear of rim and text
TITLE1 = (34, 62, 10, 25)       # row 0 title glyph box ("zsh", semibold 11 pt)
STRIP = (100, 208, 50, 440)     # rows 1+, text-free strip
TERM = (260, 860, 60, 440)      # grid region, no bars
TERM1 = (260, 860, 9, 39)       # grid on row 0's rows, beside the pill
PROFILE = (190, 250, 50, 440)   # across the sidebar edge x=220
SEAM_X = 219
TB_STRIP = (100, 800, 4, 24)    # title bar strip, clear of the buttons (x<80)
TB_BODY = (260, 860, 60, 440)
LAY_SURFACE = (100, 200, 90, 500)   # sidebar on the layered surface, rows 1+
LAY_FLAT = (100, 208, 43, 73)       # inside row 0's flat selection (41.5..74.5)
LAY_PANEL = (620, 860, 60, 440)     # inside the terminal panel, clear of bars
LAY_GAP = (893, 899, 100, 400)      # the 8 pt gap right of the panel


def load(path):
    return np.asarray(Image.open(path).convert("RGB")).astype(np.float64) / 255.0


def lin(c):
    c = np.asarray(c, dtype=np.float64)
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def lum(rgb):
    l = lin(rgb)
    return 0.2126 * l[..., 0] + 0.7152 * l[..., 1] + 0.0722 * l[..., 2]


def region(img, r):
    x0, x1, y0, y1 = r
    return img[y0 * SCALE:y1 * SCALE, x0 * SCALE:x1 * SCALE]


def contrast(a, b):
    hi, lo = max(a, b), min(a, b)
    return (hi + 0.05) / (lo + 0.05)


def surface(img, r):
    px = region(img, r)
    mean = px.reshape(-1, 3).mean(axis=0)
    return {"bytes": float(mean.mean() * 255), "Y": float(lum(px).mean())}


def profile(img):
    px = region(img, PROFILE)
    return px.mean(axis=(0, 2)) * 255     # per-column mean bytes


def seam_dip(prof):
    sx = (SEAM_X - PROFILE[0]) * SCALE
    cols = prof[sx:sx + 2]
    nbrs = np.concatenate([prof[sx - 4:sx - 1], prof[sx + 3:sx + 6]])
    return float(np.mean(nbrs) - np.min(cols)), [round(float(v), 2) for v in cols]


def frames(outdir, names):
    """Load each frame CROPPED to the window box, so every region below is in
    window points. The capture carries a 40 pt ring of backdrop around the
    window (ringcheck reads it); the .rect sidecar names both rects, and the
    offset is read from it, never assumed (screencapture -R clips at edges)."""
    out = {}
    for n in names:
        img = load(f"{outdir}/{n}.png")
        with open(f"out/{n}.rect") as fh:   # sidecars live beside the raw frames
            cx, cy, cw, ch, wx, wy, ww, wh, scale = [float(v) for v in fh.read().split()]
        s = int(round(scale))
        ox, oy = int(round((wx - cx) * s)), int(round((wy - cy) * s))
        out[n] = img[oy:oy + int(round(wh * s)), ox:ox + int(round(ww * s))]
    return out


def pill_table(imgs, field):
    """Differential pill contribution + text contrast, one field.
    Row 1 is the control against itself: it MUST be zero."""
    ctl = imgs[f"ctl-{field}"]
    rows = []
    c = surface(ctl, PILL)
    rows.append({"variant": "control-control", "d_bytes": 0.0, "d_Y": 0.0,
                 "pill_bytes": c["bytes"], "pill_Y": c["Y"]})
    y_fg = float(lum(np.array(FG)))
    for v in ("p0", "p65", "p100"):
        img = imgs[f"{v}-{field}"]
        s = surface(img, PILL)
        t1 = lum(region(img, TITLE1))
        strip = surface(img, STRIP)
        term1 = surface(img, TERM1)
        rows.append({
            "variant": v,
            "d_bytes": s["bytes"] - c["bytes"],
            "d_Y": s["Y"] - c["Y"],
            "pill_bytes": s["bytes"], "pill_Y": s["Y"],
            "pill_minus_strip_bytes": s["bytes"] - strip["bytes"],
            "pill_minus_term_bytes": s["bytes"] - term1["bytes"],
            "text_contrast_nominal": contrast(y_fg, s["Y"]),
            "text_contrast_pixels": contrast(float(np.percentile(t1, 99)), s["Y"]),
        })
    return rows


def tone_table(imgs, field):
    """Tone lift, differential against the no-tone control; within-frame
    strip:terminal lift on both frames, the control's must be ~zero."""
    ctl = imgs[f"ctl-{field}"]        # tone on, no pill
    notone = imgs[f"notone-{field}"]  # tone off, no pill
    out = {}
    for name, img in (("tone", ctl), ("notone", notone)):
        strip = surface(img, STRIP)
        term = surface(img, TERM)
        out[name] = {
            "strip_bytes": strip["bytes"], "term_bytes": term["bytes"],
            "lift_contrast": contrast(strip["Y"], term["Y"]) - 1.0,
            "lift_Y": strip["Y"] / term["Y"] - 1.0 if term["Y"] > 0 else 0.0,
            "lift_bytes": strip["bytes"] / term["bytes"] - 1.0 if term["bytes"] > 0 else 0.0,
        }
    s_t, s_n = surface(ctl, STRIP), surface(notone, STRIP)
    out["differential"] = {
        "control_control_bytes": 0.0,
        "tone_minus_notone_bytes": s_t["bytes"] - s_n["bytes"],
        "tone_minus_notone_Y": s_t["Y"] - s_n["Y"],
    }
    # seam under glass: the profile across the edge, no line expected
    prof = profile(ctl)
    dip, cols = seam_dip(prof)
    steps = np.abs(np.diff(prof))
    out["glass_profile"] = {"max_step": float(steps.max()), "seam_dip": dip, "seam_cols": cols}
    return out


def seam_table(imgs, field):
    """The 1 px line in blur/off, differential against the same scene without
    it; row 1 zero. Under glass there is no line at all (tone_table)."""
    rows = []
    for kind in ("blur", "off"):
        line = imgs[f"{kind}-line-{field}"]
        noline = imgs[f"{kind}-noline-{field}"]
        pl, pn = profile(line), profile(noline)
        sx = (SEAM_X - PROFILE[0]) * SCALE
        d_line = float(pl[sx:sx + 2].mean() - pn[sx:sx + 2].mean())
        d_zero = float(pn[sx:sx + 2].mean() - pn[sx:sx + 2].mean())
        dip_l, cols_l = seam_dip(pl)
        rows.append({
            "backdrop": kind,
            "control_control_delta": d_zero,
            "line_delta_bytes": d_line,
            "line_cols": [round(float(v), 2) for v in pl[sx:sx + 2]],
            "noline_cols": [round(float(v), 2) for v in pn[sx:sx + 2]],
            "seam_dip_with_line": dip_l,
            "max_step_with_line": float(np.abs(np.diff(pl)).max()),
        })
    return rows


def titlebar_table(imgs, field):
    """The second colour line: strip against body on both branches."""
    rows = []
    for v in ("tb-glass", "tb-tint"):
        img = imgs[f"{v}-{field}"]
        strip = surface(img, TB_STRIP)
        body = surface(img, TB_BODY)
        rows.append({
            "variant": v,
            "strip_bytes": strip["bytes"], "body_bytes": body["bytes"],
            "strip_minus_body_bytes": strip["bytes"] - body["bytes"],
            "strip_Y": strip["Y"], "body_Y": body["Y"],
            "body_body_control": 0.0,
        })
    return rows


def layered_table(imgs, field):
    img = imgs[f"lay-{field}"]
    surf = surface(img, LAY_SURFACE)
    flat = surface(img, LAY_FLAT)
    panel = surface(img, LAY_PANEL)
    gap = surface(img, LAY_GAP)
    return {
        "surface_bytes": surf["bytes"], "panel_bytes": panel["bytes"],
        "gap_bytes": gap["bytes"],
        "flat_minus_surface_bytes": flat["bytes"] - surf["bytes"],
        "flat_Y": flat["Y"], "surface_Y": surf["Y"],
        "flat_text_contrast_nominal": contrast(float(lum(np.array(FG))), flat["Y"]),
    }


def main():
    outdir = sys.argv[1] if len(sys.argv) > 1 else "srgb"
    fields = ("dark", "light")
    names = []
    for f in fields:
        names += [f"p0-{f}", f"p65-{f}", f"p100-{f}", f"ctl-{f}", f"notone-{f}",
                  f"blur-line-{f}", f"blur-noline-{f}", f"off-line-{f}", f"off-noline-{f}",
                  f"tb-glass-{f}", f"tb-tint-{f}", f"lay-{f}"]
    imgs = frames(outdir, names)
    result = {}
    for f in fields:
        result[f] = {
            "pill": pill_table(imgs, f),
            "tone": tone_table(imgs, f),
            "seam": seam_table(imgs, f),
            "titlebar": titlebar_table(imgs, f),
            "layered": layered_table(imgs, f),
        }
    with open("measure.json", "w") as fh:
        json.dump(result, fh, indent=1)

    for f in fields:
        r = result[f]
        print(f"======== field {f} ========")
        print("pill (differential vs control without pill; row 1 must be 0):")
        print(f"  {'variant':16s} {'d B':>7s} {'pill B':>7s} {'pill-strip':>10s} {'text nom':>8s} {'text px':>8s}")
        for row in r["pill"]:
            if row["variant"] == "control-control":
                print(f"  {row['variant']:16s} {row['d_bytes']:7.2f} {row['pill_bytes']:7.2f}   (zero control)")
            else:
                print(f"  {row['variant']:16s} {row['d_bytes']:7.2f} {row['pill_bytes']:7.2f} "
                      f"{row['pill_minus_strip_bytes']:10.2f} {row['text_contrast_nominal']:8.2f} {row['text_contrast_pixels']:8.2f}")
        t = r["tone"]
        print(f"tone: lift c {100*t['tone']['lift_contrast']:.1f}% (control {100*t['notone']['lift_contrast']:.1f}%), "
              f"lift Y {100*t['tone']['lift_Y']:.1f}%, lift b {100*t['tone']['lift_bytes']:.1f}%, "
              f"differential {t['differential']['tone_minus_notone_bytes']:.2f} B (zero control {t['differential']['control_control_bytes']:.2f})")
        print(f"glass profile: max step {t['glass_profile']['max_step']:.2f} B, seam dip {t['glass_profile']['seam_dip']:.2f} B")
        for row in r["seam"]:
            print(f"seam {row['backdrop']}: zero control {row['control_control_delta']:.2f}, "
                  f"line delta {row['line_delta_bytes']:.2f} B, dip {row['seam_dip_with_line']:.2f}, "
                  f"max step {row['max_step_with_line']:.2f}")
        for row in r["titlebar"]:
            print(f"titlebar {row['variant']}: strip {row['strip_bytes']:.2f} B, body {row['body_bytes']:.2f} B, "
                  f"step {row['strip_minus_body_bytes']:.2f} B")
        ly = r["layered"]
        print(f"layered: surface {ly['surface_bytes']:.2f} B, panel {ly['panel_bytes']:.2f} B, gap {ly['gap_bytes']:.2f} B, "
              f"flat selection +{ly['flat_minus_surface_bytes']:.2f} B, flat text contrast {ly['flat_text_contrast_nominal']:.2f}")


if __name__ == "__main__":
    main()
