#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

cargo ndk --version 2>/dev/null | grep -qxF "cargo-ndk $CARGO_NDK_VERSION" || {
    echo "Run scripts/dev/install-rust-tools.sh --android first." >&2
    exit 1
}

if [[ ${1:-} == --lint ]]; then
    cd "$kodosi_root/runtime"
    exec cargo ndk --target arm64-v8a --platform "$kodosi_min_sdk" \
        clippy --locked -p kodosi-runtime -p kodosi-ffi-c --no-default-features --features kodosi-ffi-c/talk --lib -- -D warnings
fi

profile="${1:-dev}"
case "$profile" in
    dev) out_profile=dev ;;
    dist) out_profile=release ;;
    *)
        echo "usage: $0 [dev|dist|--lint]" >&2
        exit 64
        ;;
esac

out_dir="$kodosi_android_dir/app/build/runtime/$out_profile"
cd "$kodosi_root/runtime"
if [[ $profile == dist ]]; then
    CARGO_TARGET_DIR="$kodosi_root/runtime/target" \
    CARGO_INCREMENTAL=0 \
    CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" \
        cargo ndk --target arm64-v8a --platform "$kodosi_min_sdk" \
        --output-dir "$out_dir" \
        rustc --locked -p kodosi-ffi-c --lib --no-default-features --features talk --crate-type cdylib \
        --profile dist -- -C link-arg=-Wl,-soname,libkodosi_ffi_c.so
else
    CARGO_TARGET_DIR="$kodosi_root/runtime/target/lane-android" \
        cargo ndk --target arm64-v8a --platform "$kodosi_min_sdk" \
        --output-dir "$out_dir" \
        rustc --locked -p kodosi-ffi-c --lib --no-default-features --features talk --crate-type cdylib \
        --profile dev -- -C link-arg=-Wl,-soname,libkodosi_ffi_c.so
fi
