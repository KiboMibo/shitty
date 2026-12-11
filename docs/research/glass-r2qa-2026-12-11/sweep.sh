#!/bin/sh
# Reproduce the R2-qa probe evidence. Run from this directory.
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

clang -fobjc-arc -Wall -framework AppKit -framework QuartzCore -o r2qaprobe r2qaprobe.m

# ringcheck must prove it is sensitive before any capture: my-field PASS,
# foreign FAIL, no real screen touched.
python3 ringcheck.py --selftest

run() { # tag, args...
  tag=$1; shift
  ./r2qaprobe --out out --tag "$tag" "$@"
  grep -a "DONE" "out/$tag.log"
  if grep -qa "REFUSED" "out/$tag.log"; then echo "REFUSED shot in $tag"; exit 2; fi
}

# corners: concentric radii from the live tree, titled and borderless (quick).
run c-titled     --scene corners --titled 1 --field 0.10
run c-borderless --scene corners --titled 0 --field 0.10

# focus: glass (the question), blur-active (the product, must hold),
# blur-follows (positive control, must change), on two far-apart fields.
for f in 0.10 0.82; do
  s=$(echo "$f" | tr -d '.'); s=$(echo "$f" | awk '{print ($1<0.5)?"dark":"light"}')
  run "g-$s"  --scene focus --backdrop glass        --field "$f"
  run "ba-$s" --scene focus --backdrop blur-active  --field "$f"
  run "bf-$s" --scene focus --backdrop blur-follows --field "$f"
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
for t in g-dark g-light ba-dark ba-light bf-dark bf-light; do
  echo "======== $t ========"; python3 measure.py srgb out "$t"
done > measurements.txt
grep -aE "RADII|MUT|CORNERS|DONE" out/c-titled.log out/c-borderless.log > corners-radii.txt
echo "sweep done"
