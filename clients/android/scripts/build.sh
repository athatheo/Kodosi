#!/usr/bin/env bash
set -euo pipefail

source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/env.sh"

mode="${1:-debug}"
cd "$kodosi_android_dir"
case "$mode" in
    debug)
        scripts/build-runtime.sh dev
        scripts/prepare-assets.sh dev --with-talk-models
        ./gradlew --quiet assembleDebug
        ;;
    release)
        scripts/build-runtime.sh dist
        scripts/prepare-assets.sh dist --with-talk-models
        ./gradlew --quiet assembleRelease
        ;;
    play)
        # Reject missing credentials before building the native libraries.
        : "${KODOSI_BUILD:?Choose a new build number for Google Play}"
        : "${KODOSI_ANDROID_KEYSTORE:?Set the path to the Play upload keystore}"
        scripts/build-runtime.sh dist
        scripts/prepare-assets.sh dist --with-talk-models
        ./gradlew --quiet -PkodosiPlay bundleRelease
        verification=$("$JAVA_HOME/bin/jarsigner" -J-Duser.language=en -verify app/build/outputs/bundle/release/app-release.aab)
        printf '%s\n' "$verification"
        grep -q '^jar verified\.' <<<"$verification" || { echo "Play bundle is unsigned." >&2; exit 1; }
        ;;
    bundle)
        scripts/build-runtime.sh dist
        scripts/prepare-assets.sh dist --with-talk-models
        ./gradlew --quiet bundleRelease
        ;;
    run)
        scripts/build-runtime.sh dev
        scripts/prepare-assets.sh dev --with-talk-models
        ./gradlew --quiet installDebug
        "$ANDROID_HOME/platform-tools/adb" shell am start -n com.kodosi.mobile.debug/com.kodosi.mobile.MainActivity
        ;;
    device-test)
        scripts/build-runtime.sh dev
        scripts/prepare-assets.sh dev --with-talk-models
        ./gradlew --quiet assembleDebug assembleDebugAndroidTest connectedDebugAndroidTest
        ;;
    *)
        echo "usage: $0 [debug|release|bundle|play|run|device-test]" >&2
        exit 64
        ;;
esac
