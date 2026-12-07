#!/usr/bin/env bash
# Shared Android Emulator E2E lifecycle and APK probe runner sourced by:
#   - hosts/nitro-ui-kit/e2e/run-android.sh
#   - hosts/rn-kit/e2e/run-android.sh
#
# Builds a real debug APK packaging the kit's staged Java host sources (`nv-host/java` or repo
# sources) + `libnv_android_shell.so` + `libembed_card.so` + shared `ProbeActivity.java`,
# installs and launches it on a connected Android device/emulator via `adb`, verifies the
# `NV_ANDROID_KIT_E2E_RESULT:` JSON marker, and uninstalls cleanly on exit.

nv_android_find_sdk() {
  if [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME" ]; then
    printf '%s\n' "$ANDROID_HOME"
    return 0
  fi
  if [ -n "${ANDROID_SDK_ROOT:-}" ] && [ -d "$ANDROID_SDK_ROOT" ]; then
    printf '%s\n' "$ANDROID_SDK_ROOT"
    return 0
  fi
  if [ -d "$HOME/Library/Android/sdk" ]; then
    printf '%s\n' "$HOME/Library/Android/sdk"
    return 0
  fi
  echo "error: Android SDK not found (set ANDROID_HOME)" >&2
  return 1
}

nv_android_find_java_home() {
  local cand
  for cand in "${JAVA_HOME:-}" "/Applications/Android Studio.app/Contents/jbr/Contents/Home"; do
    if [ -n "$cand" ] && [ -x "$cand/bin/java" ]; then
      local major
      major="$("$cand/bin/java" -version 2>&1 | sed -n 's/[^"]*"\([0-9][0-9]*\).*/\1/p' | head -n 1)"
      if [ -n "$major" ] && [ "$major" -ge 17 ] && [ "$major" -le 23 ]; then
        printf '%s\n' "$cand"
        return 0
      fi
    fi
  done
  echo "error: Gradle 8.11.1-compatible JDK (17..23) not found" >&2
  return 1
}

# Usage: nv_android_kit_e2e_run <repo_root> <kit_label> <app_id> <java_src_dir> <kit_jni_dir> <embed_card_so>
nv_android_kit_e2e_run() {
  local repo_root="$1"
  local kit_label="$2"
  local app_id="$3"
  local java_src_dir="$4"
  local kit_jni_dir="$5"
  local embed_card_so="$6"

  local sdk_dir java_home adb_bin serial
  sdk_dir="$(nv_android_find_sdk)"
  java_home="$(nv_android_find_java_home)"
  adb_bin="$sdk_dir/platform-tools/adb"
  if [ ! -x "$adb_bin" ]; then
    echo "error: adb not found at $adb_bin" >&2
    return 1
  fi

  serial="${ANDROID_SERIAL:-}"
  if [ -z "$serial" ]; then
    serial="$("$adb_bin" devices | awk '$2 == "device" { print $1; exit }')"
  fi
  if [ -z "$serial" ]; then
    echo "error: no booted Android device/emulator found via 'adb devices' (boot an AVD first)" >&2
    return 1
  fi

  local abi
  abi="$("$adb_bin" -s "$serial" shell getprop ro.product.cpu.abi | tr -d '\r\n')"
  echo "${kit_label} Android Emulator E2E: serial=$serial abi=$abi"

  local kit_abi_dir="$kit_jni_dir/$abi"
  if [ ! -f "$kit_abi_dir/libnv_android_shell.so" ]; then
    echo "error: missing native library '$kit_abi_dir/libnv_android_shell.so'" >&2
    return 1
  fi
  if [ ! -f "$embed_card_so" ]; then
    echo "error: missing native library '$embed_card_so'" >&2
    return 1
  fi

  local tmp_dir
  tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/nv-android-kit-e2e.XXXXXX")"
  trap 'rm -rf "$tmp_dir"; "$adb_bin" -s "$serial" uninstall "$app_id" >/dev/null 2>&1 || true' RETURN

  mkdir -p "$tmp_dir/app/src/main/java/io/github/nativeview/kite2e"
  mkdir -p "$tmp_dir/app/src/main/jniLibs/$abi"
  cp "$repo_root/scripts/lib/android-kit-e2e/ProbeActivity.java" \
    "$tmp_dir/app/src/main/java/io/github/nativeview/kite2e/ProbeActivity.java"
  cp "$kit_abi_dir"/*.so "$tmp_dir/app/src/main/jniLibs/$abi/"
  cp "$embed_card_so" "$tmp_dir/app/src/main/jniLibs/$abi/libembed_card.so"

  cat >"$tmp_dir/app/src/main/AndroidManifest.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
  <application android:label="${kit_label} E2E">
    <activity
        android:name="io.github.nativeview.kite2e.ProbeActivity"
        android:exported="true">
      <intent-filter>
        <action android:name="android.intent.action.MAIN" />
        <category android:name="android.intent.category.LAUNCHER" />
      </intent-filter>
    </activity>
  </application>
</manifest>
EOF

  cat >"$tmp_dir/settings.gradle.kts" <<'EOF'
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
    plugins {
        id("com.android.application") version "8.9.1"
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "nv-android-kit-e2e"
include(":app")
EOF

  cat >"$tmp_dir/gradle.properties" <<'EOF'
org.gradle.jvmargs=-Xmx2048m
android.useAndroidX=false
EOF

  cat >"$tmp_dir/app/build.gradle.kts" <<EOF
plugins {
    id("com.android.application")
}

android {
    namespace = "${app_id}"
    compileSdk = 36

    defaultConfig {
        applicationId = "${app_id}"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }

    sourceSets {
        getByName("main") {
            java.srcDir("${java_src_dir}")
        }
    }
}
EOF

  local gradlew="$repo_root/packages/backends/compose/gradlew"
  ANDROID_HOME="$sdk_dir" JAVA_HOME="$java_home" \
    "$gradlew" -p "$tmp_dir" :app:assembleDebug --no-daemon --console=plain

  local apk="$tmp_dir/app/build/outputs/apk/debug/app-debug.apk"
  if [ ! -f "$apk" ]; then
    echo "error: assembled APK not found at $apk" >&2
    return 1
  fi

  "$adb_bin" -s "$serial" uninstall "$app_id" >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" install -r "$apk"
  "$adb_bin" -s "$serial" logcat -c
  "$adb_bin" -s "$serial" shell am start -W -n "$app_id/io.github.nativeview.kite2e.ProbeActivity" \
    --es kit_label "$kit_label" --es lib_name "embed_card"

  local timeout_sec="${NV_ANDROID_E2E_TIMEOUT_SEC:-45}"
  local elapsed=0
  local result_line=""
  while [ "$elapsed" -lt "$timeout_sec" ]; do
    result_line="$("$adb_bin" -s "$serial" logcat -d -s NvAndroidKitE2E:* | grep 'NV_ANDROID_KIT_E2E_RESULT:' | tail -n 1 || true)"
    if [ -n "$result_line" ]; then
      break
    fi
    sleep 1
    elapsed=$((elapsed + 1))
  done

  if [ -z "$result_line" ]; then
    echo "error: timed out after ${timeout_sec}s waiting for NV_ANDROID_KIT_E2E_RESULT" >&2
    "$adb_bin" -s "$serial" logcat -d -t 80 >&2 || true
    return 1
  fi

  local payload="${result_line#*NV_ANDROID_KIT_E2E_RESULT: }"
  echo "${kit_label} Android Emulator E2E result: $payload"
  if ! printf '%s\n' "$payload" | grep -q '"status":"PASS"'; then
    echo "error: ${kit_label} Android Emulator E2E FAILED" >&2
    return 1
  fi
  echo "==> ${kit_label} Android Emulator E2E PASSED."
}
