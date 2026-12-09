#!/bin/bash
# Put the icon that scripts/draw-icon.mjs drew into public/icons, each size drawn at its own size,
# into a macOS icon set, and make electron/icon.icns of it.
# This script only writes electron/icon.icns inside this checkout, and runs on macOS, with iconutil.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
icons="$here/../public/icons"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
set="$work/clavilux.iconset"
mkdir "$set"
for size in 16 32 128 256 512; do
  for file in "$icons/clavilux-$size.png" "$icons/clavilux-$((size * 2)).png"; do
    [ -f "$file" ] || { echo "There is no $file; npm run assets:prepare draws it." >&2; exit 1; }
  done
  cp "$icons/clavilux-$size.png" "$set/icon_${size}x${size}.png"
  cp "$icons/clavilux-$((size * 2)).png" "$set/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$set" -o "$here/icon.icns"
echo "$here/icon.icns"
