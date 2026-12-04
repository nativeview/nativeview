#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$DEMO_DIR/../../../.." && pwd)"

BUILD_DIR="${NV_WIDGETS_ANDROID_BUILD_DIR:-$SCRIPT_DIR/build-native}"
JNI_LIBS_DIR="$BUILD_DIR/jniLibs"
RUST_TARGET="aarch64-linux-android"
PROFILE="release"
CARGO_FLAGS=(--release)

for arg in "$@"; do
  case "$arg" in
    --debug)
      PROFILE="debug"
      CARGO_FLAGS=()
      ;;
    -h|--help)
      echo "Usage: $0 [--debug]"
      echo "Cross-compiles libnativeview_widgets_demo.so (arm64-v8a) and assembles the zero-AndroidX debug APK."
      exit 0
      ;;
    *)
      echo "error: unknown flag: $arg" >&2
      exit 2
      ;;
  esac
done

SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
if [[ ! -d "$SDK_ROOT" ]]; then
  echo "error: Android SDK not found at $SDK_ROOT" >&2
  exit 1
fi
NDK_DIR="$(find "$SDK_ROOT/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)"
if [[ -z "$NDK_DIR" || ! -d "$NDK_DIR" ]]; then
  echo "error: Android NDK not found under $SDK_ROOT/ndk" >&2
  exit 1
fi
PREBUILT_DIR="$(find "$NDK_DIR/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
NDK_CLANG_AA64="$PREBUILT_DIR/bin/aarch64-linux-android24-clang"
NDK_AR="$PREBUILT_DIR/bin/llvm-ar"

# Gradle 8.11.1 requires JDK 17 or 21 (JDK 25 is rejected by Groovy/Gradle).
if JAVA_21="$(/usr/libexec/java_home -v 21 2>/dev/null)"; then
  export JAVA_HOME="$JAVA_21"
elif JAVA_17="$(/usr/libexec/java_home -v 17 2>/dev/null)"; then
  export JAVA_HOME="$JAVA_17"
fi

export ANDROID_HOME="$SDK_ROOT"
export ANDROID_SDK_ROOT="$SDK_ROOT"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_CLANG_AA64"
export CC_aarch64_linux_android="$NDK_CLANG_AA64"
export AR_aarch64_linux_android="$NDK_AR"

echo "==> [1/4] Generating NV ABI / Java / C++ headers..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nativeview-xtask -- codegen abi >/dev/null)

echo "==> [2/4] Cross-compiling nativeview-example-widgets-demo ($RUST_TARGET, $PROFILE)..."
cargo build \
  --manifest-path "$DEMO_DIR/Cargo.toml" \
  --lib \
  --target "$RUST_TARGET" \
  "${CARGO_FLAGS[@]}"

RUST_STATICLIB="$CARGO_TARGET_DIR/$RUST_TARGET/$PROFILE/libnativeview_widgets_demo.a"
if [[ ! -f "$RUST_STATICLIB" ]]; then
  echo "error: missing Rust staticlib at $RUST_STATICLIB" >&2
  exit 1
fi

echo "==> [3/4] Compiling libnativeview_widgets_demo.so (arm64-v8a) via Android NDK CMake..."
CMAKE_BUILD="$BUILD_DIR/cmake-arm64-v8a"
cmake -S "$SCRIPT_DIR/jni" -B "$CMAKE_BUILD" \
  -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$NDK_DIR/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a \
  -DANDROID_PLATFORM=android-24 \
  -DCMAKE_BUILD_TYPE=Release \
  -DNV_WIDGETS_DEMO_STATICLIB="$RUST_STATICLIB"
cmake --build "$CMAKE_BUILD" -j

mkdir -p "$JNI_LIBS_DIR/arm64-v8a"
cp "$CMAKE_BUILD/libnativeview_widgets_demo.so" "$JNI_LIBS_DIR/arm64-v8a/libnativeview_widgets_demo.so"

echo "==> [4/4] Assembling zero-AndroidX Android APK via Gradle..."
GRADLEW="$REPO_ROOT/packages/backends/compose/gradlew"
"$GRADLEW" -p "$SCRIPT_DIR" \
  -Pandroid.useAndroidX=false \
  "-PnvJniLibsDir=$JNI_LIBS_DIR" \
  assembleDebug --no-daemon

APK_PATH="$SCRIPT_DIR/build/outputs/apk/debug/nv-widgets-demo-android-debug.apk"
echo "Built Android demo APK: $APK_PATH"
