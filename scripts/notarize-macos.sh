#!/usr/bin/env bash
# Notarize one signed app bundle and staple the ticket to it.
#
# Usage: scripts/notarize-macos.sh <app-bundle-path>
#
# Requires APPLE_ID, APPLE_APP_PASSWORD, and APPLE_TEAM_ID. Secret values are
# never printed.
set -euo pipefail

: "${APPLE_ID:?APPLE_ID is not set}"
: "${APPLE_APP_PASSWORD:?APPLE_APP_PASSWORD is not set}"
: "${APPLE_TEAM_ID:?APPLE_TEAM_ID is not set}"

APP_BUNDLE="${1:-}"
if [[ -z "$APP_BUNDLE" ]]; then
    echo "usage: $0 <app-bundle-path>" >&2
    exit 1
fi
if [[ ! -d "$APP_BUNDLE" ]]; then
    echo "No app bundle at $APP_BUNDLE" >&2
    exit 1
fi

STAPLE_ATTEMPTS=5
STAPLE_DELAY_SECONDS=10
NOTARY_TIMEOUT=30m

TEMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/minisnap-notarize.XXXXXX")"
cleanup() {
    rm -rf "$TEMP_DIR"
}
trap cleanup EXIT

ZIP_PATH="$TEMP_DIR/minisnap.zip"
SUBMIT_JSON="$TEMP_DIR/submit.json"

ditto -c -k --keepParent "$APP_BUNDLE" "$ZIP_PATH"

# One place for the credentials, shared by submit and log.
notarytool() {
    xcrun notarytool "$@" \
        --apple-id "$APPLE_ID" \
        --password "$APPLE_APP_PASSWORD" \
        --team-id "$APPLE_TEAM_ID"
}

# One place for the rejection log, used by both failure paths.
print_notary_log() {
    local submission_id
    submission_id="$(jq -r '.id // empty' "$SUBMIT_JSON" 2>/dev/null || true)"
    if [[ -n "$submission_id" ]]; then
        notarytool log "$submission_id" >&2 || true
    fi
}

submit() {
    notarytool submit "$ZIP_PATH" \
        --wait \
        --timeout "$NOTARY_TIMEOUT" \
        --output-format json > "$SUBMIT_JSON"
}

if ! submit; then
    print_notary_log
    echo "Notarization submission failed" >&2
    exit 1
fi

status="$(jq -r '.status // empty' "$SUBMIT_JSON")"
if [[ "$status" != "Accepted" ]]; then
    print_notary_log
    echo "Notarization ended with status ${status:-unknown}" >&2
    exit 1
fi

attempt=1
until xcrun stapler staple "$APP_BUNDLE"; do
    if ((attempt >= STAPLE_ATTEMPTS)); then
        echo "Stapling failed after $STAPLE_ATTEMPTS attempts" >&2
        exit 1
    fi
    echo "Stapling failed; retrying in ${STAPLE_DELAY_SECONDS}s ($attempt/$STAPLE_ATTEMPTS)" >&2
    sleep "$STAPLE_DELAY_SECONDS"
    attempt=$((attempt + 1))
done

xcrun stapler validate "$APP_BUNDLE"

echo "Notarized and stapled $APP_BUNDLE"
