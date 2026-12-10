#!/usr/bin/env bash

kodosi_android_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
kodosi_root=$(cd "$kodosi_android_dir/../.." && pwd)
kodosi_main=$(python3 "$kodosi_root/scripts/dev/worktree.py" root)

source "$kodosi_root/scripts/dev/rust-tools.env"

kodosi_ndk_version=$(sed -n 's/^ndk = "\(.*\)"$/\1/p' "$kodosi_android_dir/gradle/libs.versions.toml")
kodosi_min_sdk=$(sed -n 's/^minSdk = "\(.*\)"$/\1/p' "$kodosi_android_dir/gradle/libs.versions.toml")

if [[ $(uname -s) == Darwin ]]; then
    export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
    if [[ -z ${JAVA_HOME:-} ]]; then
        brew_jdk=$(brew --prefix openjdk@21 2>/dev/null || true)
        if [[ -n $brew_jdk ]]; then
            export JAVA_HOME="$brew_jdk/libexec/openjdk.jdk/Contents/Home"
        fi
    fi
else
    export ANDROID_HOME="${ANDROID_HOME:-$kodosi_main/.tools/android/sdk}"
    export JAVA_HOME="${JAVA_HOME:-$kodosi_main/.tools/java}"
fi

export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/$kodosi_ndk_version}"
export GRADLE_USER_HOME="${GRADLE_USER_HOME:-$kodosi_main/clients/android/.tools/gradle}"
export PATH="$kodosi_main/.tools/rust/cargo-ndk-$CARGO_NDK_VERSION/bin:$PATH"
