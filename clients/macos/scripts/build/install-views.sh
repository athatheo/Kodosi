#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "usage: $0 <resources-folder>" >&2
    exit 64
fi
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)
python3 "$repository/scripts/dev/build-views.py" documents --output-dir "$1/DocumentViews"
python3 "$repository/scripts/dev/build-views.py" notes --output-dir "$1/NotesViews"
