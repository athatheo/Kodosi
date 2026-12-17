#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)
source "$root/scripts/dev/rust-tools.env"

export PATH="$main/.tools/rust/cargo-deny-$CARGO_DENY_VERSION/bin:$main/.tools/rust/cargo-machete-$CARGO_MACHETE_VERSION/bin:$PATH"

cargo-deny --version 2>/dev/null | grep -F "$CARGO_DENY_VERSION" >/dev/null || {
    echo "Run scripts/dev/install-rust-tools.sh first." >&2
    exit 1
}
cargo-machete --version 2>/dev/null | grep -F "$CARGO_MACHETE_VERSION" >/dev/null || {
    echo "Run scripts/dev/install-rust-tools.sh first." >&2
    exit 1
}

python3 "$root/scripts/dev/build-desktop-helper.py" --prepare
for workspace in runtime libs/screen libs/desktop libs/desktop/worker libs/documents/app; do
    cargo deny --manifest-path "$root/$workspace/Cargo.toml" --workspace --all-features --locked check --hide-inclusion-graph bans licenses sources
done
engine="$root/libs/browser/engine/Cargo.toml"
cargo deny --manifest-path "$engine" --locked check --hide-inclusion-graph bans sources
# download-cef is a build tool, not part of the browser distributed to users.
cargo deny --manifest-path "$engine" --locked --exclude download-cef check --hide-inclusion-graph licenses
cargo machete --skip-target-dir "$root/runtime" "$root/libs"

inventory() {
    local target=$1 workspace=$2
    shift 2
    python3 "$root/scripts/release/generate-rust-license-inventory.py" \
        --manifest "$root/$workspace/Cargo.toml" --target "$target" \
        --output-dir "$root/$workspace/target/rust-license-check/$target" "$@"
}

for target in x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc aarch64-pc-windows-msvc; do
    inventory "$target" runtime
    inventory "$target" libs/desktop/worker --root kodosi-desktop --overrides "$root/scripts/licenses/desktop-license-overrides.json"
    inventory "$target" libs/screen --root screen-helper --overrides "$root/scripts/licenses/screen-license-overrides.json"
    python3 "$root/libs/browser/packaging/build-engine.py" --check-crate-licenses "$target"
done

for target in aarch64-apple-ios aarch64-linux-android; do
    inventory "$target" runtime --no-default-features --features kodosi-ffi-c/talk
done
