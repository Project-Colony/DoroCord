#!/bin/sh
# Makes every DoroCord picture from one PNG with a transparent background:
#   sh colony/set-picture.sh FILE.png [FACE.png]
# FACE.png replaces it in the plugins, where it is about 20 px wide and a close-up reads better.
# The app icon keeps its colors. Discord fills a plugin's icon with one color and only reads how opaque
# it is, so the plugins' face turns brightness into opacity: white is solid, dark outlines are cut out.
set -eu
[ -f "${1:-}" ] && [ -f "${2:-$1}" ] || { echo 'usage: sh colony/set-picture.sh FILE.png [FACE.png]' >&2; exit 1; }
app=crates/ui-desktop/src/dorocord.png face=plugins/doro/src/face.ts
[ -f "$app" ] && [ -f "$face" ] || { echo 'run this from the repository root' >&2; exit 1; }
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
magick "$1" -background none -resize 256x256 -gravity center -extent 256x256 -strip -depth 8 -define png:color-type=6 "$t/app.png"
magick "${2:-$1}" -trim +repage -background none -resize 64x64 -gravity center -extent 64x64 \
   -background black -alpha remove -alpha off -colorspace Gray -level 15%,85% -gamma 1.3 "$t/tones.png"
magick -size 64x64 xc:white "$t/tones.png" -alpha off -compose CopyOpacity -composite -strip "$t/face.png"
{
   echo '// Made by colony/set-picture.sh, which replaces this file.'
   printf "export const FACE =\n  '<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><image width=\"64\" height=\"64\" href=\"data:image/png;base64,%s\"/></svg>';\n" "$(base64 -w0 "$t/face.png")"
} >"$t/face.ts"
# crates/runtime-desktop/src/icons.rs refuses a larger SVG.
[ "$(wc -c <"$t/face.ts")" -lt 65536 ] || { echo 'the face is over 64 KB' >&2; exit 1; }
cp "$t/app.png" "$app"
cp "$t/face.ts" "$face"
