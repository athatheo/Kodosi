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
paths=(App Sources Tests Package.swift Listen/Sources Listen/Tests Listen/Package.swift ../apple/Sources ../apple/Tests ../apple/Package.swift)
if [[ -n ${CI:-} ]]; then
    "$swiftformat" "${paths[@]}" --lint
else
    "$swiftformat" "${paths[@]}" --quiet
fi
"$swiftlint" lint --strict --quiet App Sources Tests Listen/Sources Listen/Tests ../apple/Sources ../apple/Tests
python3 "$root/clients/apple/scripts/generate-icons.py" --check
