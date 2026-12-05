#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

cd "$kodosi_android_dir"
if [[ ${1:-} == --sdk ]]; then
    exec ./gradlew --quiet lintDebug
elif [[ $# -gt 0 ]]; then
    echo "usage: $0 [--sdk]" >&2
    exit 64
fi

python3 scripts/generate-icons.py --check
if [[ -n ${CI:-} ]]; then
    ./gradlew --quiet ktlintCheck
else
    ./gradlew --quiet ktlintFormat
fi
