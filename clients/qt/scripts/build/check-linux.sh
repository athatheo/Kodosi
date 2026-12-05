#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

python3 scripts/build/verify-dependency-pins.py
./scripts/build/install-tools.sh
python3 scripts/release/verify-native-license-evidence.py

cmake="$qt/.tools/cmake/bin/cmake"
ctest="$qt/.tools/cmake/bin/ctest"

"$cmake" --preset dev
"$cmake" --build build/dev --target all_qmllint
"$cmake" --build build/dev --target kodosi-translations-check
diff -rq i18n build/dev/src/translations-check || {
    echo "Run: cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update" >&2
    exit 1
}
"$cmake" --build --preset dev
"$cmake" --build build/dev --target test_prep/all
"$ctest" --preset dev
python3 scripts/build/generate-icons.py --check
