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

cargo deny --manifest-path "$root/runtime/Cargo.toml" --workspace --locked check --hide-inclusion-graph bans licenses sources
cargo deny --manifest-path "$root/libs/screen/Cargo.toml" --workspace --locked check --hide-inclusion-graph bans licenses sources
cargo machete --skip-target-dir "$root/runtime" "$root/libs/screen"

for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
    python3 "$root/scripts/release/generate-rust-license-inventory.py" \
        --manifest "$root/runtime/Cargo.toml" \
        --target "$target" \
        --output-dir "$root/runtime/target/rust-license-check/$target"
done
