#!/usr/bin/env bash
set -euo pipefail

artifact=${1:?usage: verify-publishable.sh <app-or-archive>}
marker_key=KodosiNonPublishableBuild

if [[ -d "$artifact/Products/Applications/Kodosi.app" ]]; then
    app="$artifact/Products/Applications/Kodosi.app"
elif [[ -d "$artifact/Contents" ]]; then
    app="$artifact"
else
    echo "Kodosi app artifact not found: $artifact" >&2
    exit 1
fi

info_plist="$app/Contents/Info.plist"
resources="$app/Contents/Resources"
if [[ ! -f "$info_plist" ]]; then
    echo "Kodosi app Info.plist not found: $info_plist" >&2
    exit 1
fi

marker=$(/usr/libexec/PlistBuddy -c "Print :$marker_key" "$info_plist" 2>/dev/null || true)
if [[ -n "$marker" && "$marker" != NO && "$marker" != 0 ]]; then
    echo "Refusing non-publishable Kodosi artifact: Info.plist $marker_key=$marker" >&2
    exit 1
fi
if [[ -e "$resources/$marker_key" ]]; then
    echo "Refusing non-publishable Kodosi artifact: resource marker $resources/$marker_key" >&2
    exit 1
fi
feed=$(/usr/libexec/PlistBuddy -c "Print :SUFeedURL" "$info_plist" 2>/dev/null || true)
key=$(/usr/libexec/PlistBuddy -c "Print :SUPublicEDKey" "$info_plist" 2>/dev/null || true)
if [[ $feed != https://* || -z $key ]]; then
    echo "Refusing a Kodosi artifact without the update feed and its public key" >&2
    exit 1
fi
test -s "$resources/DesktopNotices/rust/rust-dependency-licenses.json"
test -s "$resources/DesktopNotices/LICENSE.md"
test "$(/usr/bin/shasum -a 256 "$app/Contents/Helpers/kodosi-desktop" | cut -d ' ' -f 1)" = "$(cat "$resources/kodosi-desktop.sha256")"
for program in MacOS/Kodosi MacOS/agent-browser Helpers/kodosi-screen Helpers/kodosi-desktop; do
    if LC_ALL=C grep -q -F "$HOME/" "$app/Contents/$program"; then
        echo "Refusing a Kodosi artifact whose $program names the home folder of the build, $HOME" >&2
        exit 1
    fi
done
