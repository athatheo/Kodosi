#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)
simulator="${KODOSI_IOS_SIMULATOR:-Kodosi iPhone 17 Pro Check}"

sim_id=$("$client/scripts/prepare-simulator.sh" "$simulator")
xcrun simctl boot "$sim_id" >/dev/null 2>&1 &
"$client/scripts/xcode-gen.sh"

derived=()
if [[ $main != "$root" ]]; then
    derived=(-derivedDataPath "$client/build/DerivedData" "COMPILATION_CACHE_CAS_PATH=$HOME/Library/Developer/Xcode/DerivedData/CompilationCache.noindex")
fi

cd "$client"
xcodebuild -project KodosiMobile.xcodeproj \
    -scheme KodosiMobileTests \
    -configuration Debug \
    -destination "id=$sim_id" \
    -quiet \
    COMPILER_INDEX_STORE_ENABLE=NO \
    ${derived[@]+"${derived[@]}"} \
    test
