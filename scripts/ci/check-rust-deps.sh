#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)
source "$root/scripts/dev/rust-tools.env"

export PATH="$main/.tools/rust/cargo-deny-$CARGO_DENY_VERSION/bin:$main/.tools/rust/cargo-machete-$CARGO_MACHETE_VERSION/bin:$PATH"

cargo-deny --version 2>/dev/null | grep -qF "$CARGO_DENY_VERSION" || {
    echo "Run scripts/dev/install-rust-tools.sh first." >&2
    exit 1
}
cargo-machete --version 2>/dev/null | grep -qF "$CARGO_MACHETE_VERSION" || {
    echo "Run scripts/dev/install-rust-tools.sh first." >&2
    exit 1
}

python3 "$root/scripts/dev/build-desktop-helper.py" --prepare
for workspace in runtime libs/screen libs/desktop libs/desktop/worker; do
    cargo deny --manifest-path "$root/$workspace/Cargo.toml" --workspace --locked check --hide-inclusion-graph bans licenses sources
done
cargo machete --skip-target-dir "$root/runtime" "$root/libs"

for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
    python3 "$root/scripts/release/generate-rust-license-inventory.py" \
        --manifest "$root/runtime/Cargo.toml" \
        --target "$target" \
        --output-dir "$root/runtime/target/rust-license-check/$target"
    python3 "$root/scripts/release/generate-rust-license-inventory.py" \
        --manifest "$root/libs/desktop/worker/Cargo.toml" --root kodosi-desktop \
        --overrides "$root/scripts/licenses/desktop-license-overrides.json" \
        --target "$target" \
        --output-dir "$root/libs/desktop/worker/target/license-check/$target"
done
