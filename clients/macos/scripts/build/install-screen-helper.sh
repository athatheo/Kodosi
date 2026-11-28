#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "usage: $0 <Debug|Release|WorkingTreeValidation> <contents-folder> <resources-folder>" >&2
    exit 64
fi
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)
# Xcode build phases run with a minimal PATH that excludes Cargo/Rust tools.
export PATH="$HOME/.cargo/bin:$PATH"
options=()
if [[ $1 == Debug ]]; then
    options=(--debug)
else
    options=(--notices "$3/ScreenNotices")
    export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
fi
app=$(python3 "$repository/screen/build/build-helper.py" \
    --target aarch64-apple-darwin \
    --output-dir "$2/Helpers" \
    --icon "$3/AppIcon.icns" \
    "${options[@]}")
if [[ ${CODE_SIGNING_ALLOWED:-YES} != YES || -z ${EXPANDED_CODE_SIGN_IDENTITY:-} ]]; then
    exit 0
fi
timestamp=--timestamp=none
if [[ $1 != Debug ]]; then
    timestamp=--timestamp
fi
profile_path="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles/${EXPANDED_PROVISIONING_PROFILE:-none}.provisionprofile"
profile_hash=none
if [[ -f $profile_path ]]; then
    profile_hash=$(shasum -a 256 "$profile_path" | awk '{print $1}')
fi
bin_hash=$(shasum -a 256 "$app/Contents/MacOS/kodosi-screen" | awk '{print $1}')
plist_hash=$(shasum -a 256 "$app/Contents/Info.plist" | awk '{print $1}')
sign_key="$bin_hash:$plist_hash:$1:$EXPANDED_CODE_SIGN_IDENTITY:${DEVELOPMENT_TEAM:-}:${ACTION:-}:$profile_hash"
stamp_file="${DERIVED_FILE_DIR:-}/kodosi-screen-sign.stamp"
if [[ -n ${DERIVED_FILE_DIR:-} && -f $stamp_file && "$(<"$stamp_file")" == "$sign_key" ]] && /usr/bin/codesign --verify --strict "$app" >/dev/null 2>&1; then
    exit 0
fi
# Xcode's export of an archive gives a nested app a provisioning profile only when the profile names
# that app's identifier, so the release's export.sh gives Kodosi Screen its profile after the export.
if [[ $EXPANDED_CODE_SIGN_IDENTITY == - || -z ${DEVELOPMENT_TEAM:-} || ${ACTION:-} == install ]]; then
    /usr/bin/codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --options runtime "$timestamp" "$app"
else
    "$(dirname "${BASH_SOURCE[0]}")/sign-screen-helper.sh" "$app" "$EXPANDED_CODE_SIGN_IDENTITY" "$DEVELOPMENT_TEAM" \
        "$profile_path" \
        "$timestamp"
fi
if [[ -n ${DERIVED_FILE_DIR:-} ]]; then
    mkdir -p "$DERIVED_FILE_DIR"
    printf '%s\n' "$sign_key" >"$stamp_file"
fi
