#!/usr/bin/env bash

vendor_root() {
    local folder
    folder="$(dirname "${BASH_SOURCE[0]}")/../Vendor"
    while [ "$#" -gt 0 ]; do
        if [ "$1" != --vendor ] || [ "$#" -lt 2 ]; then
            echo "Usage: $0 [--vendor <folder>]" >&2
            return 1
        fi
        folder=$2
        shift 2
    done
    CDPATH='' cd -- "$folder" && pwd
}
