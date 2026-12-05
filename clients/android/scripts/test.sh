#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

"$kodosi_android_dir/scripts/prepare-assets.sh" dev
cd "$kodosi_android_dir"
./gradlew --quiet --continue testDebugUnitTest compileDebugKotlin "$@"
