#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
root=$(cd "$client/../.." && pwd)
main=$(python3 "$root/scripts/dev/worktree.py" root)

"$root/clients/apple/scripts/install-tools.sh"
source "$root/clients/apple/Tools.env"

mkdir -p "$client/build"
cd "$client"
KODOSI_VERSION="$(<"$root/VERSION")" \
KODOSI_MACOS_DEPLOYMENT_TARGET="$(<"$client/Config/macOSDeploymentTarget")" \
    "$main/clients/apple/.tools/xcodegen-$XCODEGEN_VERSION/bin/xcodegen" \
    generate --quiet --use-cache --cache-path build/xcodegen.cache
