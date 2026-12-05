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
        echo "usage: $0 [debug|release|bundle|run|device-test]" >&2
        exit 64
        ;;
esac
