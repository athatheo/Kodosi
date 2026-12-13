#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

profile="dev"
with_talk_models=0
for arg in "$@"; do
    case "$arg" in
        dev | dist) profile=$arg ;;
        --with-talk-models) with_talk_models=1 ;;
        *)
            echo "usage: $0 [dev|dist] [--with-talk-models]" >&2
            exit 64
            ;;
    esac
done

python3 "$kodosi_root/scripts/dev/build-views.py" documents --output-dir "$kodosi_android_dir/app/build/document-views"
python3 "$kodosi_root/scripts/dev/build-views.py" notes --output-dir "$kodosi_android_dir/app/build/notes-views"

out="$kodosi_android_dir/app/build/rust-notices"
stamp="$out/.cargo-lock.sha256"
key=$(shasum -a 256 \
    "$kodosi_root/runtime/Cargo.lock" \
    "$kodosi_root/runtime/Cargo.toml" \
    "$kodosi_root"/runtime/crates/*/Cargo.toml \
    "$kodosi_root/scripts/release/canonical_json.py" \
    "$kodosi_root/scripts/release/generate-rust-license-inventory.py" \
    "$kodosi_root/scripts/licenses/rust-license-overrides.json" \
    "$kodosi_root"/scripts/licenses/rust-overrides/* \
    | awk '{print $1}' | paste -sd: -)
if [[ $profile == dist || ! -f $stamp || $(<"$stamp") != "$key" ]]; then
    python3 "$kodosi_root/scripts/release/generate-rust-license-inventory.py" \
        --manifest "$kodosi_root/runtime/Cargo.toml" --target aarch64-linux-android \
        --no-default-features --features kodosi-ffi-c/talk \
        --output-dir "$out"
    printf '%s\n' "$key" > "$stamp"
fi

if [[ $with_talk_models -eq 1 ]]; then
    python3 "$kodosi_root/scripts/dev/fetch-talk-models.py" --android-index \
        --output-dir "$kodosi_android_dir/app/build/talk-models/talk" >/dev/null
fi
