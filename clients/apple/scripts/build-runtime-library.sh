#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "usage: $0 <macosx|iphoneos|iphonesimulator> <Debug|Release|WorkingTreeValidation> <destination-folder>" >&2
    exit 64
fi

scripts=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$scripts/apple-platform.sh"
kodosi_apple_platform "$1"
repository=$(kodosi_repository_root)
case "$2" in
    Debug) profile=dev ;;
    Release)
        if [[ ${ACTION:-} == install ]]; then
            profile=dist
        else
            profile=release
        fi
        export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
        ;;
    WorkingTreeValidation)
        profile=release
        export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
        ;;
    *)
        echo "Unknown Xcode configuration: $2. Use Debug, Release or WorkingTreeValidation." >&2
        exit 64
        ;;
esac
if [[ $1 == macosx && $2 == Release ]]; then
    "$scripts/verify-kodosi-checkout.sh"
fi

viewer=
if [[ $1 != macosx ]]; then
    viewer=--no-default-features
    export CARGO_INCREMENTAL=0
    # Clear Xcode's iOS SDKROOT so Cargo host build scripts compile against the macOS SDK.
    unset SDKROOT
fi
# Xcode build phases run with a minimal PATH that excludes ~/.cargo/bin.
export PATH="$HOME/.cargo/bin:$PATH"
folder=$(python3 "$repository/scripts/build-runtime-library.py" \
    --manifest "$repository/runtime/Cargo.toml" \
    --output-dir "$repository/runtime/target/runtime-library" \
    --cargo-target-dir "$repository/runtime/target" \
    --target "$KODOSI_RUST_TARGET" \
    --profile "$profile" \
    ${viewer:+"$viewer"})
archive="$folder/libkodosi_ffi_c.a"
verify_stamp="$folder/.verified-$1"
verify_key="$(stat -f '%m:%z' "$archive"):$KODOSI_DEPLOYMENT_TARGET"
if [[ ! -f "$verify_stamp" || "$(<"$verify_stamp")" != "$verify_key" ]]; then
    "$scripts/verify-runtime-library.sh" "$1" "$folder"
    printf '%s\n' "$verify_key" >"$verify_stamp"
fi
mkdir -p "$3"
if [[ ! -f "$3/libkodosi_runtime.a" ]] || ! cmp -s "$archive" "$3/libkodosi_runtime.a"; then
    /bin/cp -c "$archive" "$3/libkodosi_runtime.a" 2>/dev/null || cp "$archive" "$3/libkodosi_runtime.a"
fi
