#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)
source "$root/scripts/dev/rust-tools.env"

install_android=0
for arg in "$@"; do
    case "$arg" in
        --android) install_android=1 ;;
        *)
            echo "usage: $0 [--android]" >&2
            exit 64
            ;;
    esac
done

cargo install --root "$main/.tools/rust/cargo-deny-$CARGO_DENY_VERSION" cargo-deny --version "$CARGO_DENY_VERSION"
cargo install --root "$main/.tools/rust/cargo-machete-$CARGO_MACHETE_VERSION" cargo-machete --version "$CARGO_MACHETE_VERSION"
if [[ $install_android -eq 1 ]]; then
    rustup target add aarch64-linux-android
    cargo install --root "$main/.tools/rust/cargo-ndk-$CARGO_NDK_VERSION" cargo-ndk --version "$CARGO_NDK_VERSION"
fi
