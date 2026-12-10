#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

python3 scripts/build/verify-dependency-pins.py
./scripts/build/install-tools.sh
python3 scripts/release/verify-native-license-evidence.py
python3 scripts/build/generate-icons.py --check

cmake="$qt/.tools/cmake/bin/cmake"

if grep -rnE '"#[0-9a-fA-F]{3,8}"|Qt\.(rgba|hsla|hsva)\(|"(white|black)"' src/qml --include='*.qml' --exclude-dir=Theme --exclude-dir=Controls; then
    echo "Take colors from KodosiTheme or from a control: clients/qt/DESIGN.md." >&2
    exit 1
fi

"$cmake" --preset dev
"$cmake" --build build/dev --target all_qmllint
"$cmake" --build build/dev --target kodosi-translations-check
diff -rq i18n build/dev/src/translations-check || {
    echo "Run: cd clients/qt && .tools/cmake/bin/cmake --build build/dev --target kodosi-translations-update" >&2
    exit 1
}
