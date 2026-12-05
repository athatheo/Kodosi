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
    Release | WorkingTreeValidation)
        profile=release
        if [[ ${ACTION:-} == install ]]; then
            profile=dist
        fi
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

viewer=()
if [[ $1 != macosx ]]; then
    viewer=(--no-default-features --features kodosi-ffi-c/talk)
fi
# Run Cargo in a clean env matching shell builds so Xcode's SDKROOT/DEVELOPER_DIR/TOOLCHAINS
# do not invalidate shared host units (aws-lc-sys, libsqlite3-sys, kodosi-runtime).
# For iOS targets, restore DEVELOPER_DIR only if xcode-select points at Command Line Tools without an iOS SDK.
xcode_developer_dir=${DEVELOPER_DIR:-}
unset SDKROOT DEVELOPER_DIR TOOLCHAINS CC CXX LD AR CFLAGS CXXFLAGS LDFLAGS CPATH
if [[ $1 == macosx ]]; then
    unset IPHONEOS_DEPLOYMENT_TARGET
    # Xcode prepends XcodeDefault.xctoolchain/usr/bin to PATH; with SDKROOT unset, raw clang
    # inside the toolchain cannot find system headers (stdlib.h) unless /usr/bin/cc (xcrun shim) runs.
    cleaned_path=""
    IFS=':' read -r -a path_parts <<< "${PATH:-}"
    for part in "${path_parts[@]}"; do
        case "$part" in
            */Contents/Developer/* | "") ;;
            *) cleaned_path="${cleaned_path:+$cleaned_path:}$part" ;;
        esac
    done
    PATH="$cleaned_path"
elif [[ -n $xcode_developer_dir ]] && ! xcrun --sdk "$1" --show-sdk-path >/dev/null 2>&1; then
    export DEVELOPER_DIR="$xcode_developer_dir"
fi
export PATH="$HOME/.cargo/bin:$PATH"
export SCCACHE_ALLOW_INCREMENTAL="${SCCACHE_ALLOW_INCREMENTAL:-1}"
cargo_target_dir="$repository/runtime/target"
if [[ $profile == dev ]]; then
    if [[ $1 == macosx ]]; then
        cargo_target_dir="$repository/runtime/target/lane-mac"
    else
        cargo_target_dir="$repository/runtime/target/lane-ios"
    fi
fi
folder=$(python3 "$repository/scripts/build-runtime-library.py" \
    --manifest "$repository/runtime/Cargo.toml" \
    --output-dir "$repository/runtime/target/runtime-library" \
    --cargo-target-dir "$cargo_target_dir" \
    --target "$KODOSI_RUST_TARGET" \
    --profile "$profile" \
    ${viewer[@]+"${viewer[@]}"})
archive="$folder/libkodosi_ffi_c.a"
mkdir -p "$3"
if [[ ! -f "$3/libkodosi_runtime.a" ]] || ! cmp -s "$archive" "$3/libkodosi_runtime.a"; then
    /bin/cp -c "$archive" "$3/libkodosi_runtime.a" 2>/dev/null || cp "$archive" "$3/libkodosi_runtime.a"
fi
