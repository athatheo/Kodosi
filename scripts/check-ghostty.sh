#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
ghostty=${KODOSI_GHOSTTY_DIR:-"$root/terminal/ghostty"}

case "$(uname -s)" in
    Darwin)
        "$ghostty/scripts/verify-third-party-notices.py"
        "$ghostty/scripts/verify-vt-third-party-notices.py" --layout android-arm64
        ;;
    Linux)
        "$ghostty/scripts/verify-vt-third-party-notices.py" --layout linux-x86_64
        "$ghostty/scripts/verify-vt-third-party-notices.py" --layout android-arm64
        ;;
esac

python3 "$root/terminal/ghostty/scripts/verify-ghostty-pins.py"
python3 "$ghostty/scripts/tests/test_digest.py"
