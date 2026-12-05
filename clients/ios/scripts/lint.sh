#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/worktree.py" root)

"$root/clients/apple/scripts/install-tools.sh"
source "$root/clients/apple/Tools.env"

swiftformat="$main/clients/apple/.tools/swiftformat-$SWIFTFORMAT_VERSION/swiftformat"
swiftlint="$main/clients/apple/.tools/swiftlint-$SWIFTLINT_VERSION/swiftlint"

cd "$client"
if [[ -n ${CI:-} ]]; then
    "$swiftformat" Sources Tests Notifications Talk --lint
else
    "$swiftformat" Sources Tests Notifications Talk --quiet
fi
"$swiftlint" lint --strict --quiet Sources Tests Notifications Talk
python3 "$root/clients/apple/scripts/generate-icons.py" --check
