#!/usr/bin/env bash
# Replace /Applications/minisnap.app with target/bundle/minisnap.app and
# launch it. Build the bundle first with `make build`; `make install` does
# both.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE_DIR="$ROOT_DIR/target/bundle/minisnap.app"
INSTALL_DIR="/Applications/minisnap.app"
# The executable's name: the same in an installed bundle, in target/bundle,
# and in a copy started with `cargo run`.
PROCESS_NAME="minisnap-app"
QUIT_TIMEOUT_SECONDS=5

if [[ ! -d "$BUNDLE_DIR" ]]; then
    echo "No bundle at $BUNDLE_DIR; run \`make build\` first." >&2
    exit 1
fi

# A running copy would keep the old code, and macOS would bring it to the
# front instead of starting the new one. Quit every copy by PID.
pids="$(pgrep -x "$PROCESS_NAME" || true)"
for pid in $pids; do
    kill "$pid"
done

waited=0
while pgrep -x "$PROCESS_NAME" >/dev/null; do
    if ((waited >= QUIT_TIMEOUT_SECONDS)); then
        echo "minisnap is still running; quit it and run this again." >&2
        exit 1
    fi
    sleep 1
    waited=$((waited + 1))
done

rm -rf "$INSTALL_DIR"
ditto "$BUNDLE_DIR" "$INSTALL_DIR"
codesign --verify --deep --strict "$INSTALL_DIR"

open "$INSTALL_DIR"

echo "Installed and launched $INSTALL_DIR"
