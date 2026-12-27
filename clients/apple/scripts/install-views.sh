#!/usr/bin/env bash
set -euo pipefail

build="$PROJECT_DIR/../../scripts/dev/build-views.py"
python3 "$build" documents --output-dir "$SCRIPT_OUTPUT_FILE_0"
python3 "$build" notes --output-dir "$SCRIPT_OUTPUT_FILE_1"
if [[ $PLATFORM_NAME == macosx ]]; then
    python3 "$build" code --output-dir "$SCRIPT_OUTPUT_FILE_2"
fi
