#!/usr/bin/env bash
# Rebuild assets/minisnap.icns from assets/icon.svg, assets/icon-16.svg and
# assets/icon-32.svg with the tools macOS ships.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MASTER_SOURCE="$ROOT_DIR/assets/icon.svg"
SMALL_SOURCE="$ROOT_DIR/assets/icon-16.svg"
MEDIUM_SOURCE="$ROOT_DIR/assets/icon-32.svg"
OUTPUT="$ROOT_DIR/assets/minisnap.icns"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

MASTER="$WORK_DIR/master.png"
ICONSET="$WORK_DIR/minisnap.iconset"
mkdir "$ICONSET"

sips -s format png "$MASTER_SOURCE" --out "$MASTER" >/dev/null

# The 16 px and 32 px drawings render at their native size; shrinking the
# master would blur the brackets and dull the arrow.
sips -s format png "$SMALL_SOURCE" --out "$ICONSET/icon_16x16.png" >/dev/null
sips -s format png "$MEDIUM_SOURCE" --out "$ICONSET/icon_16x16@2x.png" >/dev/null
sips -s format png "$MEDIUM_SOURCE" --out "$ICONSET/icon_32x32.png" >/dev/null

# The master supplies every other slot.
sips -z 64 64 "$MASTER" --out "$ICONSET/icon_32x32@2x.png" >/dev/null
for size in 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$MASTER" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$MASTER" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done

iconutil --convert icns "$ICONSET" --output "$OUTPUT"

echo "Wrote $OUTPUT"
