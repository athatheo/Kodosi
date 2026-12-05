#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

./scripts/build/install-tools.sh

cmake="$qt/.tools/cmake/bin/cmake"
ctest="$qt/.tools/cmake/bin/ctest"

"$cmake" --preset dev
"$cmake" --build --preset dev
"$cmake" --build build/dev --target test_prep/all
"$ctest" --preset dev
