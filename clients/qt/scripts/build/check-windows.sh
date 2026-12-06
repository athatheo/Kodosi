#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
root=$(cd "$qt/../.." && pwd)
cd "$qt"

./scripts/build/install-tools.sh
source "$root/scripts/dev/windows-env.sh"
kodosi_windows_env

cmake="$qt/.tools/cmake/bin/cmake.exe"
ctest="$qt/.tools/cmake/bin/ctest.exe"

"$cmake" --preset windows-dev
"$cmake" --build --preset windows-dev
"$ctest" --preset windows-dev
