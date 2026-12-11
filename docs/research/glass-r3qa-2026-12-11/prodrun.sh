#!/bin/sh
# R3-qa product evidence: hover (A7) and cmd+b on the live product, by the
# product's OWN -verbose dump. No pixels of the product window are captured
# (CLAUDE.md: the product window is not shot). Runs AFTER the synthetic sweep,
# never during it, and never during the test suites (focus).
#
#   sh prodrun.sh
#
# Two passes:
#   nonlayered  +layeredWindow  - the path where the glass pill exists;
#   layered     (default)       - the two-layer window, inspected separately.
#
# Arrival proof (CLAUDE.md: a posted event that never arrived looks like "no
# effect"): every hover prints "chrome: pointer entered/left the strip, grid
# CxR" (ui_csd_tabs.mm:356) and every grid re-count prints "window: ... grid
# A -> B" (composer.cpp:479). A7 holds iff the hover grids are all identical
# and NO window: line stands between the first and the last hover. cmd+b
# arrived iff a window: line follows each chord with columns moving.
set -e
cd "$(dirname "$0")"
ROOT=../../..
ST="$ROOT/.build/st"
[ -x "$ST" ] || ST="$(cd "$ROOT" && pwd)/.build/st"
mkdir -p prod

clang -fobjc-arc -Wall -framework AppKit -framework ApplicationServices -o r3qaevents r3qaevents.m

pass() { # name, extra args...
  name=$1; shift
  log="prod/$name.log"
  XDG_CONFIG_HOME=/nonexistent "$ST" -verbose -backgroundBlur glass -backgroundOpacity 60 \
      -tabBar sidebar -sidebarTabTint 65 "$@" -e /bin/sleep 120 > "prod/$name.out" 2> "$log" &
  pid=$!
  echo "$name pid=$pid"
  # wait for the window to exist (window server), up to 10 s
  i=0
  while [ $i -lt 50 ]; do
    if ./r3qaevents --pid "$pid" --action rect > "prod/$name.rect" 2>/dev/null; then break; fi
    i=$((i+1)); sleep 0.2
  done
  ./r3qaevents --pid "$pid" --action activate
  sleep 0.5
  ./r3qaevents --pid "$pid" --action click   # dry move + click: make key, arrival witnessed by hover lines
  # Let the startup window-size settling finish BEFORE hovering: the launch
  # re-counts the grid several times (0x0 -> ... -> final) and those are not
  # hover-induced. Wait until the resize log goes quiet for a full second.
  prev=-1; quiet=0; i=0
  while [ $i -lt 60 ]; do
    n=$(grep -c "window: .*grid" "$log" 2>/dev/null || echo 0)
    if [ "$n" = "$prev" ] && [ "$n" -gt 0 ]; then quiet=$((quiet+1)); else quiet=0; fi
    prev=$n
    [ $quiet -ge 4 ] && break
    i=$((i+1)); sleep 0.25
  done
  echo "$name settled after $i polls, resize lines=$prev"
  # three hover pairs, settle between so each crossing is its own event
  for k in 1 2 3; do
    ./r3qaevents --pid "$pid" --action hover-in;  sleep 0.6
    ./r3qaevents --pid "$pid" --action hover-out; sleep 0.6
  done
  # three cmd+b transitions: hidden, shown, hidden (revealed starts true)
  for k in 1 2 3; do
    ./r3qaevents --pid "$pid" --action cmdb; sleep 0.8
  done
  sleep 0.5
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "$name done"
}

pass nonlayered +layeredWindow
pass layered

python3 - <<'PY'
import re, sys
ok = True
for name in ("nonlayered", "layered"):
    lines = open(f"prod/{name}.log", errors="replace").read().splitlines()
    # The startup applyAutoHideChrome() prints one "left ... grid 0x0" before
    # any window exists; it is not a hover transition. Drop it.
    hover = [(i, l) for i, l in enumerate(lines)
             if "chrome: pointer" in l and not re.search(r"grid 0x0", l)]
    grids = [(i, l) for i, l in enumerate(lines) if re.search(r"window: .*grid \d+x\d+ -> \d+x\d+", l)]
    # Startup window-sizing re-counts change ROWS; a cmd+b reserve move changes
    # only COLUMNS. The last rows-changing re-count ends the startup phase;
    # hovers after it are the steady-state A7 sample. (The window settles in
    # stages with pauses, so a fixed quiet-wait cannot bound it.)
    last_startup = -1
    for i, l in grids:
        m = re.search(r"grid (\d+)x(\d+) -> (\d+)x(\d+)", l)
        if m and int(m.group(2)) != int(m.group(4)):
            last_startup = i
    steady = [(i, l) for i, l in hover if i > last_startup]
    hg = [re.search(r"grid (\d+x\d+)", l).group(1) for _, l in steady]
    print(f"==== {name} ====")
    print(f"steady hover transitions: {len(steady)}; grids: {hg}")
    for _, l in steady: print("  " + l.strip())
    for _, l in grids: print("  " + l.strip())
    if len(steady) < 6:
        print("FAIL: fewer than 6 steady hover transitions arrived"); ok = False
    if len(set(hg)) != 1:
        print("FAIL: grid changed across steady hovers (A7 broken)"); ok = False
    if steady:
        first, last = steady[0][0], steady[-1][0]
        between = [l for i, l in grids if first < i < last]
        if between:
            print(f"FAIL: {len(between)} grid re-count(s) between steady hovers"); ok = False
        else:
            print("A7: no grid re-count between first and last steady hover")
    # cmd+b: after the last hover, each chord should move columns, not rows
    after = [l for i, l in grids if hover and i > hover[-1][0]]
    moved = []
    for l in after:
        m = re.search(r"grid (\d+)x(\d+) -> (\d+)x(\d+)", l)
        if m:
            c0, r0, c1, r1 = map(int, m.groups())
            moved.append((c0, r0, c1, r1))
    print(f"cmd+b grid moves after hovers: {moved}")
    if len(moved) < 3:
        print("FAIL: fewer than 3 cmd+b re-counts arrived"); ok = False
    for c0, r0, c1, r1 in moved:
        if c0 == c1:
            print("FAIL: cmd+b did not move columns"); ok = False
        if r0 != r1:
            print("NOTE: rows moved on cmd+b (expected constant on this path)")
print("PRODRUN", "OK" if ok else "FAIL")
sys.exit(0 if ok else 1)
PY
