#!/bin/sh
# Regenerate the committed tray icons from the SVG sources.
# Requires `rsvg-convert` (librsvg) and `python3`.
#
# Outputs:
# - icon-{running,stopped,busy}.png: 128×128 (2× of the 64 px tray
#   size), committed to the repo and embedded via `include_bytes!` — used
#   on Linux and as the Windows fallback.
# - icon-{running,stopped,busy}.ico: multi-size PNG-compressed ICOs
#   (16–64 px frames), Windows-only — `Icon::from_path` lets LoadImageW
#   pick the frame matching the actual tray icon size, so the shell never
#   downscales one big bitmap (sharp at any DPI scaling).
set -eu
cd "$(dirname "$0")"

# Tray icon sizes the shell may request (SM_CXSMICON at 100–250% scaling,
# plus 48/64 for headroom).
SIZES="16 20 24 28 32 40 48 64"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

for state in running stopped busy; do
    rsvg-convert --width=128 --height=128 "icon-${state}.svg" --output="icon-${state}.png"

    frames=""
    for size in $SIZES; do
        rsvg-convert --width="$size" --height="$size" "icon-${state}.svg" \
            --output="$tmp/${state}-${size}.png"
        frames="$frames $tmp/${state}-${size}.png"
    done
    # shellcheck disable=SC2086  # frames is a deliberately word-split list
    python3 pack-ico.py "icon-${state}.ico" $frames
done

echo "regenerated icon-running/stopped/busy.png (128×128) + .ico (multi-size)"