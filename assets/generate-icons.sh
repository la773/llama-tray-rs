#!/bin/sh
# Regenerate the committed 2× tray icons from the SVG sources
#. Requires `rsvg-convert` (librsvg).
#
# Output: icon-running.png + icon-stopped.png, 128×128 (2× of the 64 px
# tray size) — committed to the repo and embedded via `include_bytes!`.
set -eu
cd "$(dirname "$0")"

for state in running stopped; do
    rsvg-convert --width=128 --height=128 "icon-${state}.svg" --output="icon-${state}.png"
done

echo "regenerated icon-running.png + icon-stopped.png (128×128, 2× of 64)"