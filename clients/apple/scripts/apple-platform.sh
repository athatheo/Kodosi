#!/usr/bin/env bash

kodosi_repository_root() {
    (cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
}

kodosi_apple_platform() {
    local record
    case "${1:-}" in
        macosx)
            KODOSI_RUST_TARGET=aarch64-apple-darwin
            KODOSI_GHOSTTY_SLICE=macos-arm64
            record=clients/macos/Config/macOSDeploymentTarget
            ;;
        iphoneos)
            KODOSI_RUST_TARGET=aarch64-apple-ios
            KODOSI_GHOSTTY_SLICE=ios-arm64
            record=clients/apple/Config/iOSDeploymentTarget
            ;;
        iphonesimulator)
            KODOSI_RUST_TARGET=aarch64-apple-ios-sim
            KODOSI_GHOSTTY_SLICE=ios-arm64-simulator
            record=clients/apple/Config/iOSDeploymentTarget
            ;;
        *)
            echo "Unknown Apple platform: ${1:-<none>}. Use macosx, iphoneos or iphonesimulator." >&2
            return 1
            ;;
    esac
    local root
    root=$(kodosi_repository_root)
    KODOSI_DEPLOYMENT_TARGET=$(<"$root/$record")
    export KODOSI_RUST_TARGET KODOSI_GHOSTTY_SLICE KODOSI_DEPLOYMENT_TARGET
    # Keep host build-script MACOSX_DEPLOYMENT_TARGET aligned with .cargo/config.toml even inside iOS Xcode builds.
    export MACOSX_DEPLOYMENT_TARGET=$(<"$root/clients/macos/Config/macOSDeploymentTarget")
    if [[ $1 != macosx ]]; then
        export IPHONEOS_DEPLOYMENT_TARGET=$KODOSI_DEPLOYMENT_TARGET
    fi
}
