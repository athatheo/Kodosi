#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "usage: $0 <Debug|Release|WorkingTreeValidation> <contents-folder> <resources-folder>" >&2
    exit 64
fi
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)
export PATH="$HOME/.cargo/bin:$PATH"
options=()
desktop_options=()
if [[ $1 == Debug ]]; then
    options=(--debug)
    desktop_options=(--debug)
else
    options=(--notices "$3/ScreenNotices")
    desktop_options=(--notices "$3/DesktopNotices")
    export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
fi
program=$(python3 "$repository/libs/screen/scripts/build-helper.py" \
    --target aarch64-apple-darwin \
    --output-dir "$2/Helpers" \
    "${options[@]}")
desktop=$(python3 "$repository/scripts/dev/build-desktop-helper.py" \
    --target aarch64-apple-darwin \
    --output-dir "$2/Helpers" \
    "${desktop_options[@]}")
if [[ ${CODE_SIGNING_ALLOWED:-YES} == YES && -n ${EXPANDED_CODE_SIGN_IDENTITY:-} ]]; then
    timestamp=--timestamp=none
    if [[ $1 != Debug ]]; then
        timestamp=--timestamp
    fi
    /usr/bin/codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --options runtime "$timestamp" "$program"
    /usr/bin/codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --options runtime "$timestamp" "$desktop"
fi
/usr/bin/shasum -a 256 "$desktop" | cut -d ' ' -f 1 > "$3/kodosi-desktop.sha256"
