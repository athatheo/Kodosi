#!/bin/bash

set -euo pipefail

cd "$(dirname "$0")/.."

usage() {
    cat <<'EOF'
Usage: ./scripts/build.sh [--source <path>] [--skip-tests] [--android]

  --source <path>   Use an existing clean Ghostty checkout as the source cache.
  --skip-tests      Skip the checks and tests of the built artifacts.
  --android         Build the Android VT artifact instead, on macOS or Linux.
EOF
}

ROOT_DIR=$(pwd)
mkdir -p "$ROOT_DIR/build"
LOCK_DIR="$ROOT_DIR/build/.native-build.lock"
if ! mkdir "$LOCK_DIR" 2>/dev/null; then
    LOCK_PID=$(cat "$LOCK_DIR/pid" 2>/dev/null || true)
    if [ -n "$LOCK_PID" ] && kill -0 "$LOCK_PID" 2>/dev/null; then
        echo "[!] Ghostty native build $LOCK_PID is already running"
        exit 1
    fi
    rm -rf "$LOCK_DIR"
    mkdir "$LOCK_DIR"
fi
printf '%s\n' "$$" > "$LOCK_DIR/pid"

cleanup() {
    if [ "${PLATFORM_GROUP:-}" = macos ]; then
        "$ROOT_DIR/scripts/metal-toolchain.sh" unmount || true
    fi
    rm -rf "$LOCK_DIR"
}
trap cleanup EXIT
SOURCE_CACHE="$ROOT_DIR/References/ghostty-upstream"
SOURCE_SUPPLIED=0
SKIP_TESTS=0
ANDROID=0

while [ $# -gt 0 ]; do
    case "$1" in
        --source)
            [ $# -ge 2 ] || { printf '%s\n' '--source requires a path' >&2; exit 1; }
            SOURCE_CACHE="$2"
            SOURCE_SUPPLIED=1
            shift 2
            ;;
        --skip-tests)
            SKIP_TESTS=1
            shift
            ;;
        --android)
            ANDROID=1
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            echo "[!] unknown argument: $1"
            usage
            exit 1
            ;;
    esac
done

case "$(uname -s)-$(uname -m)" in
    Darwin-arm64)
        PLATFORM_GROUP=macos
        GHOSTTY_REF_FILE="$ROOT_DIR/MacOSGhostty.ref"
        ;;
    Linux-x86_64)
        PLATFORM_GROUP=linux
        GHOSTTY_REF_FILE="$ROOT_DIR/LinuxGhostty.ref"
        ;;
    MINGW64_NT* | MSYS_NT* | CLANGARM64_NT*)
        PLATFORM_GROUP=windows
        GHOSTTY_REF_FILE="$ROOT_DIR/WindowsGhostty.ref"
        ;;
    *)
        echo "[!] Ghostty builds on Apple silicon macOS, x86_64 Linux or Windows, not $(uname -s)-$(uname -m)" >&2
        exit 1
        ;;
esac
if [ "$ANDROID" -eq 1 ]; then
    if [ "$PLATFORM_GROUP" = windows ]; then
        echo "[!] the Android VT artifact builds on macOS or Linux" >&2
        exit 1
    fi
    PLATFORM_GROUP=android
    GHOSTTY_REF_FILE="$ROOT_DIR/AndroidGhostty.ref"
fi
GHOSTTY_REF=$(tr -d '[:space:]' < "$GHOSTTY_REF_FILE")

if [ -e "$SOURCE_CACHE" ] || [ -L "$SOURCE_CACHE" ]; then
    if [ ! -e "$SOURCE_CACHE/.git" ] || ! git -C "$SOURCE_CACHE" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
        printf '[!] source cache is not a Git checkout; left untouched: %s\n' "$SOURCE_CACHE" >&2
        exit 1
    fi
elif [ "$SOURCE_SUPPLIED" -eq 1 ]; then
    printf '[!] supplied source checkout does not exist: %s\n' "$SOURCE_CACHE" >&2
    exit 1
else
    mkdir -p "$(dirname "$SOURCE_CACHE")"
    git clone --config core.longpaths=true https://github.com/ghostty-org/ghostty "$SOURCE_CACHE"
fi

SOURCE_CACHE=$(cd "$SOURCE_CACHE" && pwd -P)
SOURCE_DIR="$ROOT_DIR/build/ghostty-source"
if [ "$SOURCE_CACHE" = "$SOURCE_DIR" ] || [[ "$SOURCE_CACHE" == "$SOURCE_DIR/"* ]] ||
    { [ -e "$SOURCE_DIR" ] && [ "$SOURCE_CACHE" -ef "$SOURCE_DIR" ]; }; then
    printf '[!] source cache overlaps the disposable build checkout; left untouched: %s\n' "$SOURCE_CACHE" >&2
    exit 1
fi

ZIG_BIN=$("$ROOT_DIR/scripts/install-zig.sh")
PATH="$(dirname "$ZIG_BIN"):$PATH"
export PATH
if [ "$PLATFORM_GROUP" = macos ]; then
    METAL_TOOLCHAIN=$("$ROOT_DIR/scripts/metal-toolchain.sh" mount)
    export GHOSTTY_METAL="$METAL_TOOLCHAIN/usr/bin/metal"
    export GHOSTTY_METALLIB="$METAL_TOOLCHAIN/usr/bin/metallib"
fi

if ! git -C "$SOURCE_CACHE" cat-file -e "$GHOSTTY_REF^{commit}" 2>/dev/null; then
    git -C "$SOURCE_CACHE" fetch origin "$GHOSTTY_REF"
fi
if [ "$(git -C "$SOURCE_CACHE" rev-parse "$GHOSTTY_REF^{commit}")" != "$GHOSTTY_REF" ]; then
    echo "[!] Ghostty ref did not resolve exactly"
    exit 1
fi

rm -rf "$SOURCE_DIR"
git clone --quiet --no-checkout --config core.longpaths=true "$SOURCE_CACHE" "$SOURCE_DIR"
git -C "$SOURCE_DIR" checkout --quiet --detach "$GHOSTTY_REF"
if [ -n "$(git -C "$SOURCE_DIR" status --porcelain)" ]; then
    echo "[!] isolated Ghostty source is dirty before patching"
    exit 1
fi

"$ROOT_DIR/scripts/apply-patches.sh" "$SOURCE_DIR"
PATCH_APPLICATION_DIGEST=$(
    python3 "$ROOT_DIR/scripts/digest.py" patch-application "$SOURCE_DIR" "$GHOSTTY_REF"
)

if [ "$PLATFORM_GROUP" = windows ]; then
    "$ROOT_DIR/scripts/build-windows-vt-artifact.sh" \
        "$SOURCE_DIR" \
        "$PATCH_APPLICATION_DIGEST"
    exit 0
fi

ZIG_STORE_DIGEST=$("$ROOT_DIR/scripts/prepare-zig-store.sh" "$SOURCE_DIR")

if [ "$PLATFORM_GROUP" = android ]; then
    "$ROOT_DIR/scripts/build-android-vt-artifact.sh" \
        "$SOURCE_DIR" \
        "$PATCH_APPLICATION_DIGEST" \
        "$ZIG_STORE_DIGEST" \
        "$SKIP_TESTS"
    exit 0
fi

if [ "$PLATFORM_GROUP" = linux ]; then
    "$ROOT_DIR/scripts/build-linux-vt-artifact.sh" \
        "$SOURCE_DIR" \
        "$PATCH_APPLICATION_DIGEST" \
        "$ZIG_STORE_DIGEST" \
        "$SKIP_TESTS"
    exit 0
fi

STAGED_DIR="$ROOT_DIR/build/artifacts"
rm -rf "$STAGED_DIR"
APPLE_SLICES=()
while IFS= read -r slice; do
    APPLE_SLICES+=("$slice")
done < <("$ROOT_DIR/scripts/native-build-options.sh" slices)
for slice in "${APPLE_SLICES[@]}"; do
    "$ROOT_DIR/scripts/build-ghostty.sh" "$SOURCE_DIR" "$slice" "$STAGED_DIR/$slice"
done

VENDOR_STAGE=$(mktemp -d "$ROOT_DIR/build/vendor-stage.XXXXXX")
cleanup_vendor_stage() {
    rm -rf "$VENDOR_STAGE"
}
trap 'cleanup_vendor_stage; cleanup' EXIT

"$ROOT_DIR/scripts/package-artifacts.sh" \
    "$STAGED_DIR" \
    "$VENDOR_STAGE/GhosttyKit.xcframework" \
    "$VENDOR_STAGE/GhosttyVt/macos-arm64" \
    "$VENDOR_STAGE/symbols"

# Preserve existing non-Apple VT artifacts since VENDOR_STAGE replaces Vendor atomically.
for layout in linux-x86_64 windows-x86_64 windows-arm64 android-arm64; do
    artifact="$ROOT_DIR/Vendor/GhosttyVt/$layout"
    if [ -e "$artifact" ] || [ -e "$artifact.version" ]; then
        if [ ! -d "$artifact" ] || [ ! -f "$artifact.version" ]; then
            echo "[!] $layout VT artifact and metadata must both exist" >&2
            exit 1
        fi
        cp -R "$artifact" "$VENDOR_STAGE/GhosttyVt/$layout"
        cp "$artifact.version" "$VENDOR_STAGE/GhosttyVt/$layout.version"
        python3 "$ROOT_DIR/scripts/verify-ghostty-pins.py" --working-tree --vendor "$VENDOR_STAGE" --platform "${layout%%-*}"
    fi
done

# shellcheck disable=SC1091
source Toolchain.env
# shellcheck disable=SC1091
source NativeBuild.env
RENDERER_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact "$VENDOR_STAGE/GhosttyKit.xcframework")
VT_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact "$VENDOR_STAGE/GhosttyVt/macos-arm64")
COMBINED_ARCHIVE="$VENDOR_STAGE/GhosttyKit.xcframework/macos-arm64/libghostty.a"
COMBINED_ARCHIVE_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" file "$COMBINED_ARCHIVE")
PATCHES_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact Patches/ghostty)
ZIG_PATCHES_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact Patches/zig)
SYMBOLS_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact "$VENDOR_STAGE/symbols")
GHOSTTY_BUILD_OPTION_VECTOR=$("$ROOT_DIR/scripts/native-build-options.sh" vector)
cat > "$VENDOR_STAGE/libghostty.version" <<EOF
package_version=$(tr -d '[:space:]' < VERSION)
ghostty_commit=$GHOSTTY_REF
patches_sha256=$PATCHES_DIGEST
patch_application_sha256=$PATCH_APPLICATION_DIGEST
zig_version=$ZIG_VERSION
zig_target=$ZIG_TARGET
zig_sha256=$ZIG_SHA256
zig_patches_sha256=$ZIG_PATCHES_DIGEST
zig_store_sha256=$ZIG_STORE_DIGEST
metal_toolchain_build=$METAL_TOOLCHAIN_BUILD
metal_toolchain_dmg_sha256=$METAL_TOOLCHAIN_DMG_SHA256
combined_archive_sha256=$COMBINED_ARCHIVE_DIGEST
ghostty_build_options=$GHOSTTY_BUILD_OPTION_VECTOR
renderer_target=$GHOSTTY_BUILD_MACOS_TARGET
renderer_cpu=$GHOSTTY_BUILD_CPU
renderer_optimize=$GHOSTTY_BUILD_OPTIMIZE
renderer_artifact_sha256=$RENDERER_DIGEST
vt_target=$GHOSTTY_BUILD_MACOS_TARGET
vt_cpu=$GHOSTTY_BUILD_CPU
vt_optimize=$GHOSTTY_BUILD_OPTIMIZE
vt_artifact_sha256=$VT_DIGEST
symbol_manifest_sha256=$SYMBOLS_DIGEST
EOF

for slice in "${APPLE_SLICES[@]}"; do
    [ "$slice" != macos-arm64 ] || continue
    SLICE_DIR="$VENDOR_STAGE/GhosttyKit.xcframework/$slice"
    SLICE_TARGET=$("$ROOT_DIR/scripts/native-build-options.sh" target "$slice")
    SLICE_ARCHIVE_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" file "$SLICE_DIR/libghostty.a")
    SLICE_ARTIFACT_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" artifact "$SLICE_DIR")
    SLICE_SYMBOLS_DIGEST=$(python3 "$ROOT_DIR/scripts/digest.py" file "$VENDOR_STAGE/symbols/$slice-strong.txt")
    SLICE_BUILD_OPTION_VECTOR=$("$ROOT_DIR/scripts/native-build-options.sh" vector "$slice")
    cat > "$VENDOR_STAGE/libghostty-$slice.version" <<EOF
package_version=$(tr -d '[:space:]' < VERSION)
ghostty_commit=$GHOSTTY_REF
patches_sha256=$PATCHES_DIGEST
patch_application_sha256=$PATCH_APPLICATION_DIGEST
zig_version=$ZIG_VERSION
zig_target=$ZIG_TARGET
zig_sha256=$ZIG_SHA256
zig_patches_sha256=$ZIG_PATCHES_DIGEST
zig_store_sha256=$ZIG_STORE_DIGEST
metal_toolchain_build=$METAL_TOOLCHAIN_BUILD
metal_toolchain_dmg_sha256=$METAL_TOOLCHAIN_DMG_SHA256
combined_archive_sha256=$SLICE_ARCHIVE_DIGEST
ghostty_build_options=$SLICE_BUILD_OPTION_VECTOR
library_identifier=$slice
renderer_target=$SLICE_TARGET
renderer_cpu=$GHOSTTY_BUILD_CPU
renderer_optimize=$GHOSTTY_BUILD_OPTIMIZE
slice_artifact_sha256=$SLICE_ARTIFACT_DIGEST
vt_target=$SLICE_TARGET
vt_cpu=$GHOSTTY_BUILD_CPU
vt_optimize=$GHOSTTY_BUILD_OPTIMIZE
symbol_manifest_sha256=$SLICE_SYMBOLS_DIGEST
EOF
done

if [ "$SKIP_TESTS" -eq 0 ]; then
    python3 "$ROOT_DIR/scripts/verify-ghostty-pins.py" \
        --working-tree --vendor "$VENDOR_STAGE" --platform macos --patched-source "$SOURCE_DIR"
    "$ROOT_DIR/scripts/verify-vendored-artifact.sh" --vendor "$VENDOR_STAGE"
    "$ROOT_DIR/scripts/sanitize-native-boundary.sh" --vendor "$VENDOR_STAGE"

    # Upstream's whole suite takes long, so this runs the tests that the patches add, in
    # Ghostty's tests and in libghostty-vt's. One process per binary keeps their logs out of
    # the output, which Zig shows for a passing shard.
    PATCH_TESTS=()
    PATCH_TEST_FILTERS=()
    while IFS= read -r test_name; do
        PATCH_TESTS+=("$test_name")
        PATCH_TEST_FILTERS+=("-Dtest-filter=$test_name")
    done < <(sed -n 's/^+test "\(.*\)" {$/\1/p' Patches/ghostty/*.patch)
    if [ "${#PATCH_TESTS[@]}" -gt 0 ]; then
        PATCH_TEST_DIR="$ROOT_DIR/build/patch-tests"
        rm -rf "$PATCH_TEST_DIR"
        (
            cd "$SOURCE_DIR"
            env \
                CLANG_MODULE_CACHE_PATH="$ROOT_DIR/build/cache/clang-module-cache/patch-tests" \
                ZIG_GLOBAL_CACHE_DIR="${ZIG_GLOBAL_CACHE_DIR:-$ROOT_DIR/build/cache/zig-global}" \
                ZIG_LOCAL_CACHE_DIR="$ROOT_DIR/build/cache/patch-tests/zig-local" \
                zig build test test-lib-vt test-lib-vt-build \
                --system "$SOURCE_DIR/zig-pkg" --prefix "$PATCH_TEST_DIR" \
                -Demit-test-exe=true -Dtest-shards=1 "${PATCH_TEST_FILTERS[@]}"
        )

        # A filter that matches no test passes, and Zig counts the tests that ran without
        # naming them, so the installed binaries run again for their runner to name each test.
        for test_binary in ghostty-test ghostty-vt-c-test; do
            test_log="$PATCH_TEST_DIR/$test_binary.log"
            if ! (cd "$SOURCE_DIR" && "$PATCH_TEST_DIR/bin/$test_binary") > "$test_log" 2>&1 ||
                ! grep -Eq '^All [0-9]+ tests passed\.$' "$test_log"; then
                cat "$test_log" >&2
                echo "[!] $test_binary skipped or failed one of the Zig tests that the patches add" >&2
                exit 1
            fi
        done
        for test_name in "${PATCH_TESTS[@]}"; do
            if ! grep -Fq -e ".test.$test_name..." "$PATCH_TEST_DIR"/*.log; then
                echo "[!] no Zig test binary ran the test that a patch adds: $test_name" >&2
                exit 1
            fi
        done
        echo "[*] passed the ${#PATCH_TESTS[@]} Zig tests that the patches add"
    fi
fi

if [ ! -e "$ROOT_DIR/Vendor" ]; then
    mv "$VENDOR_STAGE" "$ROOT_DIR/Vendor"
else
    VENDOR_SWAP_HELPER="$ROOT_DIR/build/vendor-swap"
    xcrun clang -x c -o "$VENDOR_SWAP_HELPER" - <<'C'
#include <stdio.h>
#include <sys/stdio.h>

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    if (renamex_np(argv[1], argv[2], RENAME_SWAP) == 0) return 0;
    perror("renamex_np");
    return 1;
}
C
    "$VENDOR_SWAP_HELPER" "$VENDOR_STAGE" "$ROOT_DIR/Vendor"
    rm -rf "$VENDOR_STAGE"
fi

if [ "$SKIP_TESTS" -eq 0 ]; then
    "$ROOT_DIR/scripts/test.sh"
    swift test
fi

echo "[*] renderer: Vendor/GhosttyKit.xcframework (${APPLE_SLICES[*]})"
echo "[*] VT: Vendor/GhosttyVt/macos-arm64"
