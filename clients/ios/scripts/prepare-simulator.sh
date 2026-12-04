#!/usr/bin/env bash
set -euo pipefail

name=${1:?Usage: prepare-simulator.sh <simulator name>}

id=$(xcrun simctl list devices available -j | python3 -c '
import json
import sys
name = sys.argv[1]
devices = json.load(sys.stdin)["devices"]
for runtime, entries in devices.items():
    if "iOS" not in runtime:
        continue
    for device in entries:
        if device["name"] == name and device["isAvailable"]:
            print(device["udid"])
            raise SystemExit
' "$name")

if [[ -z "$id" ]]; then
    device_type=com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro
    runtime=$(xcrun simctl list runtimes available -j | python3 -c '
import json
import sys
device_type = sys.argv[1]
runtimes = [
    entry for entry in json.load(sys.stdin)["runtimes"]
    if entry.get("platform") == "iOS"
    and entry.get("isAvailable")
    and any(d.get("identifier") == device_type for d in entry.get("supportedDeviceTypes", ()))
]
if not runtimes:
    raise SystemExit("No iOS simulator runtime supports " + device_type)
runtimes.sort(key=lambda entry: [int(part) for part in entry["version"].split(".")])
print(runtimes[-1]["identifier"])
' "$device_type")
    id=$(xcrun simctl create "$name" "$device_type" "$runtime")
fi

printf '%s\n' "$id"
