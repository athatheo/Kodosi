#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
rust_version=$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$root/rust-toolchain.toml")

docker build --quiet --build-arg "RUST_VERSION=$rust_version" \
    --tag kodosi-windows-cross --file "$root/scripts/windows-cross.Dockerfile" "$root/scripts" >/dev/null
MSYS_NO_PATHCONV=1 docker run --rm \
    --volume "$root:/src" \
    --volume kodosi-cargo-registry:/usr/local/cargo/registry \
    --volume kodosi-xwin-cache:/cache/xwin \
    --workdir /src \
    --env CARGO_BUILD_WARNINGS=deny \
    --env CARGO_INCREMENTAL=0 \
    --env KODOSI_GHOSTTY_CHECK_ONLY=1 \
    kodosi-windows-cross bash -euo pipefail -c \
    "cargo xwin clippy --manifest-path runtime/Cargo.toml --locked --target x86_64-pc-windows-msvc --target-dir runtime/target/docker --workspace --lib --bins -- -D warnings"
