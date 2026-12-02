#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo "usage: $0 <macosx|iphoneos|iphonesimulator> <runtime-library-folder>" >&2
    exit 64
fi

scripts=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$scripts/apple-platform.sh"
kodosi_apple_platform "$1"
archive="$2/libkodosi_ffi_c.a"

# C code that Rust crates build targets the SDK version unless the deployment target is passed through.
later=$(kodosi_later_deployment_targets "$archive")
if [[ -n "$later" ]]; then
    echo "The $1 runtime library $archive needs $1 $(xargs <<<"$later"). The deployment target is $KODOSI_DEPLOYMENT_TARGET." >&2
    exit 1
fi
