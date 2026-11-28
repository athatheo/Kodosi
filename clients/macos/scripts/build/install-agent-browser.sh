#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "usage: $0 <Debug|Release|WorkingTreeValidation> <executable-folder> <resources-folder>" >&2
    exit 64
fi
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)
# Xcode build phases run with a minimal PATH that excludes Cargo/Rust tools.
export PATH="$HOME/.cargo/bin:$PATH"
MACOSX_DEPLOYMENT_TARGET=$(<"$repository/clients/macos/Config/macOSDeploymentTarget")
export MACOSX_DEPLOYMENT_TARGET
notices=()
if [[ $1 != Debug ]]; then
    notices=(--notices "$3/AgentBrowserNotices")
fi
program=$(python3 "$repository/scripts/build-agent-browser.py" \
    --target aarch64-apple-darwin \
    --output-dir "$2" \
    ${notices[@]+"${notices[@]}"})
if [[ ${CODE_SIGNING_ALLOWED:-YES} == YES && -n ${EXPANDED_CODE_SIGN_IDENTITY:-} ]]; then
    timestamp=--timestamp=none
    if [[ $1 != Debug ]]; then
        timestamp=--timestamp
    fi
    bin_hash=$(shasum -a 256 "$program" | awk '{print $1}')
    sign_key="$bin_hash:$1:$EXPANDED_CODE_SIGN_IDENTITY"
    stamp_file="${DERIVED_FILE_DIR:-}/agent-browser-sign.stamp"
    if [[ -n ${DERIVED_FILE_DIR:-} && -f $stamp_file && "$(<"$stamp_file")" == "$sign_key" ]] && /usr/bin/codesign --verify --strict "$program" >/dev/null 2>&1; then
        exit 0
    fi
    /usr/bin/codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --options runtime "$timestamp" "$program"
    if [[ -n ${DERIVED_FILE_DIR:-} ]]; then
        mkdir -p "$DERIVED_FILE_DIR"
        printf '%s\n' "$sign_key" >"$stamp_file"
    fi
fi
