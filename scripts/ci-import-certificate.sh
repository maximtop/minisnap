#!/usr/bin/env bash
# Import the Developer ID certificate into a temporary keychain on a fresh CI
# runner and make it usable by codesign, or remove that keychain again.
#
# Usage: scripts/ci-import-certificate.sh [--remove] <keychain-path>
#
# Importing requires MACOS_CERTIFICATE_P12 (base64-encoded .p12) and
# MACOS_CERTIFICATE_PASSWORD. Secret values are never printed.
set -euo pipefail

umask 077

REMOVE_MODE=false
if [[ "${1:-}" == "--remove" ]]; then
    REMOVE_MODE=true
    shift
fi

KEYCHAIN_PATH="${1:?usage: ci-import-certificate.sh [--remove] <keychain-path>}"
KEYCHAIN_PASSWORD_BYTES=24

# Print each path from `security list-keychains -d user`, one per line.
read_user_keychains() {
    local listed="$1"
    local keychain
    while IFS= read -r keychain; do
        keychain="${keychain#"${keychain%%[![:space:]]*}"}"
        keychain="${keychain%\"}"
        keychain="${keychain#\"}"
        if [[ -n "$keychain" ]]; then
            printf '%s\n' "$keychain"
        fi
    done <<< "$listed"
}

if [[ "$REMOVE_MODE" == true ]]; then
    # Deleting the keychain also removes it from the search list, and must
    # happen even when reading or rewriting the list fails.
    if [[ -e "$KEYCHAIN_PATH" ]]; then
        security delete-keychain "$KEYCHAIN_PATH"
    fi

    # Restoring the list is best effort; the keychain is already gone.
    if ! user_keychains="$(security list-keychains -d user 2>/dev/null)"; then
        echo "::warning::could not read the user keychain search list" >&2
        exit 0
    fi
    remaining=()
    while IFS= read -r keychain; do
        if [[ "$keychain" != "$KEYCHAIN_PATH" ]]; then
            remaining+=("$keychain")
        fi
    done < <(read_user_keychains "$user_keychains")

    if (( ${#remaining[@]} > 0 )); then
        if ! security list-keychains -d user -s "${remaining[@]}"; then
            echo "::warning::could not restore the user keychain search list" >&2
        fi
    fi
    exit 0
fi

# Capture before changing the list, so a failure stops the script under -e.
user_keychains="$(security list-keychains -d user)"

P12_PATH="${RUNNER_TEMP:?RUNNER_TEMP is not set}/minisnap-certificate.p12"
KEYCHAIN_PASSWORD="$(openssl rand -hex "$KEYCHAIN_PASSWORD_BYTES")"

# Remove the decoded certificate on success, failure, and interruption.
trap 'rm -f "$P12_PATH"' EXIT

printf '%s' "${MACOS_CERTIFICATE_P12:?MACOS_CERTIFICATE_P12 is not set}" \
    | base64 --decode > "$P12_PATH"
chmod 600 "$P12_PATH"

security create-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN_PATH"
security unlock-keychain -p "$KEYCHAIN_PASSWORD" "$KEYCHAIN_PATH"
# No timeout and no lock on sleep, so the build never waits for an unlock.
security set-keychain-settings "$KEYCHAIN_PATH"

security import "$P12_PATH" \
    -k "$KEYCHAIN_PATH" \
    -P "${MACOS_CERTIFICATE_PASSWORD:?MACOS_CERTIFICATE_PASSWORD is not set}" \
    -T /usr/bin/codesign
security set-key-partition-list \
    -S apple-tool:,apple: \
    -s \
    -k "$KEYCHAIN_PASSWORD" \
    "$KEYCHAIN_PATH"

keychains=("$KEYCHAIN_PATH")
while IFS= read -r keychain; do
    keychains+=("$keychain")
done < <(read_user_keychains "$user_keychains")

security list-keychains -d user -s "${keychains[@]}"

rm -f "$P12_PATH"

security find-identity -v -p codesigning "$KEYCHAIN_PATH"
