#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EXAMPLE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$EXAMPLE_DIR/../../../.." && pwd)"

DEBUG=0

usage() {
  cat <<'EOF'
Usage: ./packages/modules/app-scene/example/android/build-apk.sh [--debug]

Cross-compiles libnve_app_scene_demo.so and libnve_android_shell.so for arm64-v8a,
stages JNI libraries, and assembles a runnable debug APK via hosts/compose-kit/gradlew.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) DEBUG=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

PROFILE_DIR="release"
CARGO_PROFILE_ARGS=(--release)
CMAKE_BUILD_TYPE="Release"
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE_DIR="debug"
  CARGO_PROFILE_ARGS=()
  CMAKE_BUILD_TYPE="Debug"
fi

if [[ -n "${ANDROID_HOME:-}" ]]; then
  SDK_ROOT="$ANDROID_HOME"
elif [[ -n "${ANDROID_SDK_ROOT:-}" ]]; then
  SDK_ROOT="$ANDROID_SDK_ROOT"
elif [[ -d "$HOME/Library/Android/sdk" ]]; then
  SDK_ROOT="$HOME/Library/Android/sdk"
elif [[ -d "$HOME/Android/Sdk" ]]; then
  SDK_ROOT="$HOME/Android/Sdk"
else
  echo "error: Android SDK not found; set ANDROID_HOME." >&2
  exit 1
fi
export ANDROID_HOME="$SDK_ROOT"
export ANDROID_SDK_ROOT="$SDK_ROOT"

latest_dir() {
  local base="$1"
  local found=""
  if [[ -d "$base" ]]; then
    found="$(find "$base" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)"
  fi
  printf '%s' "$found"
}

NDK_DIR="${ANDROID_NDK_HOME:-$(latest_dir "$SDK_ROOT/ndk")}"
if [[ -z "$NDK_DIR" || ! -d "$NDK_DIR" ]]; then
  echo "error: Android NDK not found under $SDK_ROOT/ndk" >&2
  exit 1
fi

PREBUILT_DIR="$(find "$NDK_DIR/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
NDK_CLANG_AA64="$PREBUILT_DIR/bin/aarch64-linux-android24-clang"
NDK_AR="$PREBUILT_DIR/bin/llvm-ar"
LIBCXX_SHARED="$PREBUILT_DIR/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so"

# Avoid Eclipse OpenJ9 with Android Gradle/D8 (see docs/UPSTREAM.md).
is_openj9_java() {
  local java_bin="$1"
  [[ -x "$java_bin" ]] && "$java_bin" -version 2>&1 | grep -qi "OpenJ9"
}
if command -v java >/dev/null 2>&1 && is_openj9_java "$(command -v java)"; then
  for cand in \
    "/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
    /Library/Java/JavaVirtualMachines/*/Contents/Home \
    "$HOME"/Library/Java/JavaVirtualMachines/*/Contents/Home; do
    if [[ -x "$cand/bin/java" ]] && ! is_openj9_java "$cand/bin/java"; then
      export JAVA_HOME="$cand"
      export PATH="$cand/bin:$PATH"
      echo "==> Switched from OpenJ9 to HotSpot JDK: $JAVA_HOME"
      break
    fi
  done
fi

NATIVE_BUILD="$SCRIPT_DIR/build-native"
JNI_ARM64="$NATIVE_BUILD/jniLibs/arm64-v8a"
CMAKE_BUILD="$NATIVE_BUILD/cmake-arm64"
mkdir -p "$JNI_ARM64"

EXAMPLE_TARGET_DIR="${CARGO_TARGET_DIR:-$EXAMPLE_DIR/target}"

echo "==> [1/4] Cross-compiling libnve_app_scene_demo.so (aarch64-linux-android, $PROFILE_DIR)..."
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_CLANG_AA64" \
CC_aarch64_linux_android="$NDK_CLANG_AA64" \
AR_aarch64_linux_android="$NDK_AR" \
cargo build --manifest-path "$EXAMPLE_DIR/Cargo.toml" --lib \
  --target aarch64-linux-android "${CARGO_PROFILE_ARGS[@]}"

DEMO_SO="$EXAMPLE_TARGET_DIR/aarch64-linux-android/$PROFILE_DIR/libnve_app_scene_demo.so"
if [[ ! -f "$DEMO_SO" ]]; then
  echo "error: expected cdylib not found at $DEMO_SO" >&2
  exit 1
fi

echo "==> [2/4] Generating ABI bindings & building libnve_android_shell.so (arm64-v8a, $CMAKE_BUILD_TYPE)..."
(cd "$REPO_ROOT" && cargo run --locked -q -p nve-cli -- codegen abi)

CMAKE_GEN_ARGS=()
if command -v ninja >/dev/null 2>&1; then
  CMAKE_GEN_ARGS=(-G Ninja)
fi

cmake -S "$REPO_ROOT/hosts/android-shell" -B "$CMAKE_BUILD" "${CMAKE_GEN_ARGS[@]}" \
  -DNVE_RUNTIME_CARGO_TARGET=aarch64-linux-android \
  -DCMAKE_TOOLCHAIN_FILE="$NDK_DIR/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a \
  -DANDROID_PLATFORM=android-24 \
  -DANDROID_STL=c++_shared \
  -DCMAKE_BUILD_TYPE="$CMAKE_BUILD_TYPE"
cmake --build "$CMAKE_BUILD" --target nve_android_shell

SHELL_SO="$CMAKE_BUILD/libnve_android_shell.so"
if [[ ! -f "$SHELL_SO" ]]; then
  echo "error: expected libnve_android_shell.so not found at $SHELL_SO" >&2
  exit 1
fi

echo "==> [3/4] Staging arm64-v8a JNI libraries..."
cp -f "$DEMO_SO" "$JNI_ARM64/libnve_app_scene_demo.so"
cp -f "$SHELL_SO" "$JNI_ARM64/libnve_android_shell.so"
cp -f "$LIBCXX_SHARED" "$JNI_ARM64/libc++_shared.so"

printf 'sdk.dir=%s\n' "$SDK_ROOT" > "$SCRIPT_DIR/local.properties"

echo "==> [4/4] Assembling debug APK via hosts/compose-kit/gradlew..."
"$REPO_ROOT/hosts/compose-kit/gradlew" -p "$SCRIPT_DIR" assembleDebug --no-daemon

APK_PATH="$SCRIPT_DIR/build/outputs/apk/debug/android-debug.apk"
if [[ ! -f "$APK_PATH" ]]; then
  APK_PATH="$(find "$SCRIPT_DIR/build/outputs/apk/debug" -name '*.apk' | head -n 1)"
fi
echo "==> Ready: $APK_PATH"
