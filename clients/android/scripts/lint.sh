#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

cd "$kodosi_android_dir"
python3 scripts/generate-icons.py --check
if [[ -n ${CI:-} ]]; then
    ./gradlew --quiet ktlintCheck
else
    ./gradlew --quiet ktlintFormat
fi
