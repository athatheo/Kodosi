#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)

mode="debug"
check_strings=0
for arg in "$@"; do
    case "$arg" in
        debug | release | working-tree) mode=$arg ;;
        --check-strings) check_strings=1 ;;
        *)
            echo "usage: $0 [debug|release|working-tree] [--check-strings]" >&2
            exit 64
            ;;
    esac
done

"$client/scripts/xcode-gen.sh"

derived=()
if [[ $main != "$root" ]]; then
    derived=(-derivedDataPath "$client/build/DerivedData" "COMPILATION_CACHE_CAS_PATH=$HOME/Library/Developer/Xcode/DerivedData/CompilationCache.noindex")
fi

shared_packages=()
if [[ $mode == debug && -z ${CI:-} ]]; then
    shared_packages=(-clonedSourcePackagesDirPath "$main/.tools/xcode/SourcePackages")
fi

cd "$client"
case "$mode" in
    debug)
        xcodebuild -project KodosiDesktop.xcodeproj \
            -scheme KodosiDesktop \
            -configuration Debug \
            -destination 'platform=macOS' \
            -quiet \
            COMPILER_INDEX_STORE_ENABLE=NO \
            ${shared_packages[@]+"${shared_packages[@]}"} \
            ${derived[@]+"${derived[@]}"} \
            build
        if [[ -d build/DerivedData/Build/Products/Debug/Kodosi.app ]]; then
            echo "Built app: $PWD/build/DerivedData/Build/Products/Debug/Kodosi.app"
        fi
        if [[ $check_strings -eq 1 ]]; then
            python3 "$root/clients/apple/scripts/sync-string-catalogs.py" --check --app macos
        fi
        ;;
    release)
        xcodebuild -project KodosiDesktop.xcodeproj \
            -scheme KodosiDesktop \
            -configuration Release \
            -destination 'generic/platform=macOS' \
            ${derived[@]+"${derived[@]}"} \
            build
        ;;
    working-tree)
        python3 "$root/third_party/ghostty/scripts/verify-ghostty-pins.py" --working-tree
        KODOSI_WORKING_TREE_VALIDATION=1 swift test --package-path "$root/clients/apple"
        KODOSI_WORKING_TREE_VALIDATION=1 xcodebuild -project KodosiDesktop.xcodeproj \
            -scheme WorkingTreeValidation \
            -configuration WorkingTreeValidation \
            -archivePath build/working-tree/KodosiDesktop.xcarchive \
            -destination 'generic/platform=macOS' \
            ${derived[@]+"${derived[@]}"} \
            archive
        ;;
esac
