#!/usr/bin/env bash
set -euo pipefail

client=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
root=$(cd "$client/../.." && pwd)
version=$(<"$root/VERSION")

"$client/scripts/xcode-gen.sh"
cd "$client"
scripts/release/archive.sh build/archive/KodosiDesktop.xcarchive
scripts/release/export.sh build/archive/KodosiDesktop.xcarchive build/export
scripts/release/notarize.sh build/export/Kodosi.app
scripts/release/package-dmg.sh build/export/Kodosi.app "build/export/Kodosi-$version.dmg"
