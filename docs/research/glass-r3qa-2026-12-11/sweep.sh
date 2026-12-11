#!/bin/sh
# Reproduce the R3-qa probe evidence. Run from this directory.
# Probes run ONE AT A TIME (no concurrent GUI agent); the python suite / unit /
# plt runs are done separately, before or after, never during (focus).
#
#   sh sweep.sh
#
# Every frame is gated mechanically by the probe's stack walk (foreign window
# in the rect -> no file) and then by ringcheck.py (the ring must be my own
# synthetic field). A refused shot or a failed ringcheck stops the sweep.
set -e
cd "$(dirname "$0")"
mkdir -p out srgb

clang -fobjc-arc -Wall -framework AppKit -framework QuartzCore -o r3qaprobe r3qaprobe.m

# ringcheck must prove it is sensitive before any capture: my-field PASS,
# foreign FAIL, no real screen touched.
python3 ringcheck.py --selftest

run() { # tag, args...
  tag=$1; shift
  ./r3qaprobe --out out --tag "$tag" "$@"
  grep -a "DONE" "out/$tag.log"
  if grep -qa "REFUSED" "out/$tag.log"; then echo "REFUSED shot in $tag"; exit 2; fi
}

# Two fields far apart in brightness (CLAUDE.md: an element seen through is
# measured on two fields, the worst number taken).
for f in 0.10 0.82; do
  s=$(echo "$f" | awk '{print ($1<0.5)?"dark":"light"}')

  # The non-layered glass path: the pill at the scale ends and the default,
  # the control without it, and the control without the tone.
  run "p65-$s"    --scene pill --field "$f" --tint 65  --pill 1 --tone 1
  run "p0-$s"     --scene pill --field "$f" --tint 0   --pill 1 --tone 1
  run "p100-$s"   --scene pill --field "$f" --tint 100 --pill 1 --tone 1
  run "ctl-$s"    --scene pill --field "$f" --tint 65  --pill 0 --tone 1
  run "notone-$s" --scene pill --field "$f" --tint 65  --pill 0 --tone 0

  # The seam: blur/off keep the 1 px line and shade(0.30); the controls drop
  # only the line. Glass draws none (the ctl/notone frames above).
  run "blur-line-$s"   --scene seam --field "$f" --backdrop blur --seam 1
  run "blur-noline-$s" --scene seam --field "$f" --backdrop blur --seam 0
  run "off-line-$s"    --scene seam --field "$f" --backdrop off  --seam 1
  run "off-noline-$s"  --scene seam --field "$f" --backdrop off  --seam 0

  # The title bar's tint line: the Clear sheet under glass, the flat tint
  # under blur.
  run "tb-glass-$s" --scene titlebar --field "$f" --backdrop glass --strip glass
  run "tb-tint-$s"  --scene titlebar --field "$f" --backdrop blur  --strip tint

  # The layered default path: no pill, flat selection, surface and panel.
  run "lay-$s" --scene layered --field "$f"
done

# privacy gate on every frame, then dimension check (screencapture -R clips).
python3 ringcheck.py out/*.png
python3 - <<'PY'
import glob
from PIL import Image
for p in sorted(glob.glob('out/*.png')):
    r=[float(v) for v in open(p[:-4]+'.rect').read().split()]
    exp=(int(round(r[2]*r[8])), int(round(r[3]*r[8])))
    assert Image.open(p).size==exp, f"CLIP {p}"
print("dimensions ok")
PY

# absolute colours read in sRGB (T6: capture lands in display P3).
for p in out/*.png; do
  sips --matchTo '/System/Library/ColorSync/Profiles/sRGB Profile.icc' "$p" --out "srgb/$(basename "$p")" >/dev/null 2>&1
done
python3 measure.py srgb > measurements.txt
grep -aE "PILL|RADII|LAYERED|TITLEBAR|SEAM|DONE" out/*.log > live-tree.txt
echo "sweep done"
