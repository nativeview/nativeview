#!/usr/bin/env bash
# Live Android Emulator (`Pixel_10`, arm64-v8a) instrumentation runner for `hosts/android-shell`
# + `packages/modules/native-component/android` over real `libnv_android_shell.so` JNI.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=scripts/lib/android-emu-e2e.sh
source "$REPO_ROOT/scripts/lib/android-emu-e2e.sh"

AVD_NAME="${NV_ANDROID_AVD:-Pixel_10}"
KEEP_EMULATOR=0
while [ $# -gt 0 ]; do
  case "$1" in
    --avd) AVD_NAME="$2"; shift 2 ;;
    --keep-emulator) KEEP_EMULATOR=1; shift ;;
    -h|--help) echo "usage: $0 [--avd <name>] [--keep-emulator]"; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; exit 2 ;;
  esac
done

SDK_DIR="$(nv_android_find_sdk)"
JAVA_HOME_DIR="$(nv_android_find_java_home)"
NDK_ROOT="$(nv_android_find_ndk "$SDK_DIR")"
HOST_TAG="$(nv_android_ndk_host_tag)"
ADB_BIN="$SDK_DIR/platform-tools/adb"
APP_ID="io.github.nativeview.shelle2e"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nv-android-shell-e2e.XXXXXX")"
cleanup() {
  if [ -n "${NV_ANDROID_SERIAL:-}" ]; then
    "$ADB_BIN" -s "$NV_ANDROID_SERIAL" uninstall "$APP_ID" >/dev/null 2>&1 || true
  fi
  if [ "$KEEP_EMULATOR" -eq 0 ]; then
    nv_android_shutdown_emulator "$SDK_DIR"
  fi
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

nv_android_ensure_emulator "$SDK_DIR" "$AVD_NAME"
ABI="$("$ADB_BIN" -s "$NV_ANDROID_SERIAL" shell getprop ro.product.cpu.abi | tr -d '\r\n')"
echo "Android Shell E2E: serial=$NV_ANDROID_SERIAL abi=$ABI"

JNI_ABI_DIR="$TMP_DIR/app/src/main/jniLibs/$ABI"
nv_android_build_shell_libs "$REPO_ROOT" "$SDK_DIR" "$ABI" "$JNI_ABI_DIR" 24

# Compile the native E2E probe app `.so` for the emulator ABI with NDK Clang.
case "$ABI" in
  arm64-v8a) CLANG_PREFIX="aarch64-linux-android24" ;;
  x86_64) CLANG_PREFIX="x86_64-linux-android24" ;;
  *) echo "error: unsupported Android ABI '$ABI'" >&2; exit 1 ;;
esac
NDK_CXX="$NDK_ROOT/toolchains/llvm/prebuilt/$HOST_TAG/bin/${CLANG_PREFIX}-clang++"
"$NDK_CXX" -std=c++20 -shared -fPIC -Wall -Wextra -Werror -fvisibility=hidden -static-libstdc++ \
  -I"$REPO_ROOT/packages/core/host-cxx/include" \
  -I"$REPO_ROOT/packages/modules/native-component/cxx/include" \
  "$REPO_ROOT/hosts/android-shell/e2e/probe_app.cpp" \
  -o "$JNI_ABI_DIR/libnv_android_e2e_app.so"

mkdir -p "$TMP_DIR/app/src/main/java/io/github/nativeview/shelle2e"
cp "$REPO_ROOT/hosts/android-shell/e2e/ShellProbeActivity.java" \
  "$TMP_DIR/app/src/main/java/io/github/nativeview/shelle2e/ShellProbeActivity.java"

cat >"$TMP_DIR/app/src/main/AndroidManifest.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
  <application android:label="NV Android Shell E2E">
    <activity
        android:name="io.github.nativeview.shelle2e.ShellProbeActivity"
        android:exported="true">
      <intent-filter>
        <action android:name="android.intent.action.MAIN" />
        <category android:name="android.intent.category.LAUNCHER" />
      </intent-filter>
    </activity>
  </application>
</manifest>
EOF

cat >"$TMP_DIR/settings.gradle.kts" <<'EOF'
pluginManagement {
    repositories { google(); mavenCentral(); gradlePluginPortal() }
    plugins { id("com.android.application") version "8.9.1" }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories { google(); mavenCentral() }
}
rootProject.name = "nv-android-shell-e2e"
include(":app")
EOF

cat >"$TMP_DIR/gradle.properties" <<'EOF'
org.gradle.jvmargs=-Xmx2048m
android.useAndroidX=false
EOF

cat >"$TMP_DIR/app/build.gradle.kts" <<EOF
plugins { id("com.android.application") }
android {
    namespace = "${APP_ID}"
    compileSdk = 36
    defaultConfig {
        applicationId = "${APP_ID}"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "1.0"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { jniLibs { useLegacyPackaging = true } }
    sourceSets {
        getByName("main") {
            java.srcDir("${REPO_ROOT}/packages/core/host-java/src/main/java")
            java.srcDir("${REPO_ROOT}/packages/backends/android/src/main/java")
            java.srcDir("${REPO_ROOT}/packages/modules/native-component/android/src/main/java")
        }
    }
}
EOF

ANDROID_HOME="$SDK_DIR" JAVA_HOME="$JAVA_HOME_DIR" \
  "$REPO_ROOT/packages/backends/compose/gradlew" -p "$TMP_DIR" :app:assembleDebug --no-daemon --console=plain

APK="$TMP_DIR/app/build/outputs/apk/debug/app-debug.apk"
"$ADB_BIN" -s "$NV_ANDROID_SERIAL" uninstall "$APP_ID" >/dev/null 2>&1 || true
"$ADB_BIN" -s "$NV_ANDROID_SERIAL" install -r "$APK"
"$ADB_BIN" -s "$NV_ANDROID_SERIAL" logcat -c
"$ADB_BIN" -s "$NV_ANDROID_SERIAL" shell am start -W -n "$APP_ID/io.github.nativeview.shelle2e.ShellProbeActivity"

TIMEOUT_SEC="${NV_ANDROID_E2E_TIMEOUT_SEC:-45}"
ELAPSED=0
RESULT_LINE=""
while [ "$ELAPSED" -lt "$TIMEOUT_SEC" ]; do
  RESULT_LINE="$("$ADB_BIN" -s "$NV_ANDROID_SERIAL" logcat -d -s NvAndroidShellE2E:* | grep 'NV_ANDROID_SHELL_E2E_RESULT:' | tail -n 1 || true)"
  if [ -n "$RESULT_LINE" ]; then break; fi
  sleep 1
  ELAPSED=$((ELAPSED + 1))
done

if [ -z "$RESULT_LINE" ]; then
  echo "error: timed out after ${TIMEOUT_SEC}s waiting for NV_ANDROID_SHELL_E2E_RESULT" >&2
  "$ADB_BIN" -s "$NV_ANDROID_SERIAL" logcat -d -t 80 >&2 || true
  exit 1
fi

PAYLOAD="${RESULT_LINE#*NV_ANDROID_SHELL_E2E_RESULT: }"
echo "Android Shell E2E result: $PAYLOAD"
if ! printf '%s\n' "$PAYLOAD" | jq -e '
  .status == "PASS"
  and .mixed_text == "Mixed Updated: 1"
  and .gauge_created == 1
  and .gauge_updated == 1
  and .gauge_released == 1
  and (.scroll_y > 0)
  and .final_status == "press=1 gauge=1 close=1"
' >/dev/null; then
  echo "error: Android Shell E2E FAILED" >&2
  exit 1
fi
echo "==> Android Shell + NativeComponent Android Emulator E2E PASSED."
