#!/bin/sh

set -eu

if [ "$#" -ne 1 ]; then
    echo "usage: $0 PREFIX" >&2
    exit 2
fi

prefix=$1

install -Dm755 st "$prefix/bin/st"
install -Dm644 bin/st/shitty.desktop "$prefix/share/applications/shitty.desktop"
install -Dm644 bin/st/shitty.svg "$prefix/share/icons/hicolor/scalable/apps/shitty.svg"
