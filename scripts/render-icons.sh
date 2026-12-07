#!/usr/bin/env bash
# Render every icon mask in assets/icons at 40x40 and the menu bar templates in
# assets/menubar.svg and assets/menubar-stop.svg at 36x36 from their SVG sources
# with rsvg-convert.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICONS_DIR="$ROOT_DIR/assets/icons"
MENUBAR_SOURCE="$ROOT_DIR/assets/menubar.svg"
MENUBAR_OUTPUT="$ROOT_DIR/assets/menubar@2x.png"
MENUBAR_STOP_SOURCE="$ROOT_DIR/assets/menubar-stop.svg"
MENUBAR_STOP_OUTPUT="$ROOT_DIR/assets/menubar-stop@2x.png"

for source in "$ICONS_DIR"/*.svg; do
    output="${source%.svg}.png"
    rsvg-convert --width 40 --height 40 --format png "$source" --output "$output"
done

rsvg-convert --width 36 --height 36 --format png "$MENUBAR_SOURCE" --output "$MENUBAR_OUTPUT"
rsvg-convert --width 36 --height 36 --format png "$MENUBAR_STOP_SOURCE" --output "$MENUBAR_STOP_OUTPUT"

echo "Wrote the icon masks to $ICONS_DIR and the menu bar templates to $ROOT_DIR/assets"
