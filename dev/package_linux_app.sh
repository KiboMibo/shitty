#!/usr/bin/env sh
# Package the Linux iced `shitty` desktop application into an AppDir + tarball.
set -eu

ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
OUT_DIR="${1:-$ROOT_DIR/.build-linux-app}"
ARCH="$(uname -m)"

cd "$ROOT_DIR"

echo "==> Building libshitty_vt.a"
./build a

echo "==> Building release Linux iced app (apps/linux)"
SHITTY_VT_LIB_DIR="$ROOT_DIR/.build" \
  cargo build --manifest-path "$ROOT_DIR/apps/linux/Cargo.toml" --release --bin shitty

BIN="$ROOT_DIR/apps/linux/target/release/shitty"
APPDIR="$OUT_DIR/Shitty.AppDir"
rm -rf "$APPDIR"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "$BIN" "$APPDIR/usr/bin/shitty"
install -m 0644 "$ROOT_DIR/bin/st/shitty.desktop" "$APPDIR/usr/share/applications/shitty.desktop"
install -m 0644 "$ROOT_DIR/bin/st/shitty.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/shitty.svg"
ln -sf usr/bin/shitty "$APPDIR/AppRun"
cp "$ROOT_DIR/bin/st/shitty.desktop" "$APPDIR/shitty.desktop"
cp "$ROOT_DIR/bin/st/shitty.svg" "$APPDIR/shitty.svg"

TARBALL="$OUT_DIR/shitty-linux-${ARCH}.tar.gz"
tar -C "$OUT_DIR" -czf "$TARBALL" Shitty.AppDir
echo "==> Packaged $TARBALL"
