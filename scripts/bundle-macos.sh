#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE_DIR="$ROOT_DIR/target/bundle/minisnap.app"
CONTENTS_DIR="$BUNDLE_DIR/Contents"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
BUNDLE_SHORT_VERSION="${BUNDLE_SHORT_VERSION:-}"
BUNDLE_VERSION="${BUNDLE_VERSION:-}"

cd "$ROOT_DIR"

plutil -lint assets/Info.plist
cargo build --release -p minisnap-app

rm -rf "$BUNDLE_DIR"
mkdir -p "$CONTENTS_DIR/MacOS" "$CONTENTS_DIR/Resources"

cp target/release/minisnap-app "$CONTENTS_DIR/MacOS/minisnap-app"
cp assets/Info.plist "$CONTENTS_DIR/Info.plist"
cp LICENSE assets/FONT-LICENSES.txt "$CONTENTS_DIR/Resources/"
cp assets/minisnap.icns "$CONTENTS_DIR/Resources/minisnap.icns"

# Stamp a requested version into the bundle's copy only; assets/Info.plist
# keeps the local development version.
if [[ -n "$BUNDLE_SHORT_VERSION" ]]; then
    plutil -replace CFBundleShortVersionString -string "$BUNDLE_SHORT_VERSION" "$CONTENTS_DIR/Info.plist"
fi
if [[ -n "$BUNDLE_VERSION" ]]; then
    plutil -replace CFBundleVersion -string "$BUNDLE_VERSION" "$CONTENTS_DIR/Info.plist"
fi

if [[ "$CODESIGN_IDENTITY" == "-" ]]; then
    codesign --force --sign "$CODESIGN_IDENTITY" "$BUNDLE_DIR"
else
    # Hardened runtime and a secure timestamp are required for notarization.
    # --timestamp needs network access.
    codesign --force --sign "$CODESIGN_IDENTITY" --options runtime --timestamp "$BUNDLE_DIR"
fi
codesign --verify --deep --strict "$BUNDLE_DIR"

echo "Bundled $BUNDLE_DIR"
