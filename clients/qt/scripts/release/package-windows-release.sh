#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/../build/tools.sh"
version=$(python3 scripts/release/product-version.py)
export SOURCE_DATE_EPOCH="$(python3 scripts/release/source-date-epoch.py --source-root .)"

preset=windows-release
destination=build/release
options=()
case "${1:-}" in
    "") ;;
    --store)
        preset=windows-store
        destination=build/store
        options+=(--store)
        ;;
    *) echo "usage: $0 [--store]" >&2; exit 64 ;;
esac
build="build/$preset"
rm -rf "$build"
"$cmake" --preset "$preset" ${KODOSI_MSIX_PUBLISHER:+"-DKODOSI_MSIX_PUBLISHER=$KODOSI_MSIX_PUBLISHER"}
"$cmake" --build --preset "$preset"
"$ctest" --preset "$preset"
"$cmake" --install "$build" --prefix "$build/layout"

mkdir -p "$destination"
package="$destination/kodosi-$version-windows-$KODOSI_WINDOWS_ARCH.msix"
./scripts/release/package-msix.sh "$build/layout" "$package"
python3 scripts/release/verify-windows-package.py "$package" "${options[@]}" \
    --target "$KODOSI_RUST_TARGET" \
    --build-dir "$build" \
    --qt-root ".tools/Qt/$KODOSI_QT_ARCH"
