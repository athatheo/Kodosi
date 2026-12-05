#!/usr/bin/env bash
set -euo pipefail

qt=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$qt"

./scripts/build/install-tools.sh
cmake="$qt/.tools/cmake/bin/cmake"
ctest="$qt/.tools/cmake/bin/ctest"
version=$(python3 scripts/release/product-version.py)
source_date_epoch=$(python3 scripts/release/source-date-epoch.py --source-root .)
packages=(
    "kodosi_${version}_amd64.deb"
    "kodosi-${version}-linux-x86_64.tar.gz"
    "kodosi-bin-${version}-1-x86_64.pkg.tar.zst"
)

rm -rf build/release build/second-packages
SOURCE_DATE_EPOCH="$source_date_epoch" "$cmake" --preset release
SOURCE_DATE_EPOCH="$source_date_epoch" "$cmake" --build --preset release
"$cmake" --build build/release --target test_prep/all
"$ctest" --preset release
./scripts/release/package-linux.sh build/release build/release
./scripts/release/package-linux.sh build/release build/second-packages
for package in "${packages[@]}"; do
    cmp "build/release/$package" "build/second-packages/$package" || {
        echo "The second build made another $package." >&2
        exit 1
    }
done
rm -rf build/second-packages
for package in "${packages[@]}"; do
    python3 scripts/release/verify-linux-package.py --build-dir build/release "build/release/$package"
done
