#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)

mode="simulator"
check_strings=0
for arg in "$@"; do
    case "$arg" in
        simulator | device) mode=$arg ;;
        --check-strings) check_strings=1 ;;
        *)
            echo "usage: $0 [simulator|device] [--check-strings]" >&2
            exit 64
            ;;
    esac
done

"$client/scripts/xcode-gen.sh"

derived=()
if [[ $main != "$root" ]]; then
    derived=(-derivedDataPath "$client/build/DerivedData" "COMPILATION_CACHE_CAS_PATH=$HOME/Library/Developer/Xcode/DerivedData/CompilationCache.noindex")
fi

cd "$client"
case "$mode" in
    simulator)
        xcodebuild -project KodosiMobile.xcodeproj \
            -scheme KodosiMobile \
            -configuration Debug \
            -destination 'generic/platform=iOS Simulator' \
            -quiet \
            COMPILER_INDEX_STORE_ENABLE=NO \
            ${derived[@]+"${derived[@]}"} \
            build
        if [[ $check_strings -eq 1 ]]; then
            python3 "$root/clients/apple/scripts/sync-string-catalogs.py" --check --app ios
        fi
        ;;
    device)
        xcodebuild -project KodosiMobile.xcodeproj \
            -scheme KodosiMobile \
            -configuration Release \
            -destination 'generic/platform=iOS' \
            -allowProvisioningUpdates \
            ${derived[@]+"${derived[@]}"} \
            build
        ;;
esac
