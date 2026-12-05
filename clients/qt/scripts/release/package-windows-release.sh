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
version=$(python3 scripts/release/product-version.py)
export SOURCE_DATE_EPOCH="$(python3 scripts/release/source-date-epoch.py --source-root .)"

rm -rf build/windows-release
"$cmake" --preset windows-release ${KODOSI_MSIX_PUBLISHER:+"-DKODOSI_MSIX_PUBLISHER=$KODOSI_MSIX_PUBLISHER"}
"$cmake" --build --preset windows-release
"$ctest" --preset windows-release
"$cmake" --install build/windows-release --prefix build/windows-release/layout

mkdir -p build/release
package="build/release/kodosi-$version-windows-$KODOSI_WINDOWS_ARCH.msix"
./scripts/release/package-msix.sh build/windows-release/layout "$package"
python3 scripts/release/verify-windows-package.py "$package" \
    --target "$KODOSI_RUST_TARGET" \
    --build-dir build/windows-release \
    --qt-root ".tools/Qt/$KODOSI_QT_ARCH"
