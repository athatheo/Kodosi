#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

python3 scripts/build/verify-dependency-pins.py
./scripts/build/install-tools.sh
python3 scripts/release/verify-native-license-evidence.py
python3 scripts/build/generate-icons.py --check

cmake="$qt/.tools/cmake/bin/cmake"

"$cmake" --preset dev
"$cmake" --build build/dev --target all_qmllint
"$cmake" --build build/dev --target kodosi-translations-check
diff -rq i18n build/dev/src/translations-check || {
    echo "Run: cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update" >&2
    exit 1
}
