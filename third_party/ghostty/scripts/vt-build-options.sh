#!/bin/bash

# Builders source the array; the pin verifier reads the same options as one line.
VT_OPTIONS=(
    "emit-lib-vt=true"
    "target=${1:?missing VT target}"
    "cpu=${2:?missing VT CPU}"
    "optimize=${3:?missing VT optimization}"
    "strip=true"
)
VT_VECTOR=$(IFS=,; printf '%s' "${VT_OPTIONS[*]}")
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
    printf '%s\n' "$VT_VECTOR"
fi
