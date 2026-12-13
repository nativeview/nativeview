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

nv_android_find_ndk() {
  local sdk_dir="$1"
  if [ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt" ]; then
    printf '%s\n' "$ANDROID_NDK_HOME"
    return 0
  fi
  local latest=""
  local cand
  while IFS= read -r cand; do
    if [ -n "$cand" ] && [ -d "$cand/toolchains/llvm/prebuilt" ]; then
      latest="$cand"
    fi
  done < <(find "$sdk_dir/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V)
  if [ -n "$latest" ]; then
    printf '%s\n' "$latest"
    return 0
  fi
  echo "error: Android NDK not found under '$sdk_dir/ndk' (set ANDROID_NDK_HOME)" >&2
  return 1
}

nv_android_ndk_host_tag() {
  case "$(uname -s)" in
    Darwin) printf 'darwin-x86_64\n' ;;
    Linux) printf 'linux-x86_64\n' ;;
    *) echo "error: unsupported host OS '$(uname -s)' for Android NDK" >&2; return 1 ;;
  esac
}

NV_ANDROID_SERIAL=""
NV_ANDROID_WE_BOOTED_EMU=0
NV_ANDROID_EMU_PID=""
NV_ANDROID_EMU_LOG=""
NV_ANDROID_USE_APKSIM=0

# Prints the `android` CLI binary path if the host supports `apksim` (macOS arm64 / Linux x86_64).
nv_android_find_apksim_cli() {
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"
  if ! { { [ "$os" = "Darwin" ] && [ "$arch" = "arm64" ]; } || { [ "$os" = "Linux" ] && [ "$arch" = "x86_64" ]; }; }; then
    return 1
  fi
  if command -v android >/dev/null 2>&1; then
    command -v android
    return 0
  fi
  if [ "$os" = "Darwin" ] && [ -x /opt/homebrew/bin/android ]; then
    printf '%s\n' "/opt/homebrew/bin/android"
    return 0
  fi
  return 1
}

nv_android_apksim_abi() {
  case "$(uname -s):$(uname -m)" in
    Darwin:arm64) printf 'arm64-v8a\n' ;;
    Linux:x86_64) printf 'x86_64\n' ;;
    *) return 1 ;;
  esac
}

nv_android_wake_emulator() {
  local adb_bin="$1"
  local serial="$2"
  "$adb_bin" -s "$serial" shell svc power stayon true >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" shell wm dismiss-keyguard >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" shell settings put global window_animation_scale 0 >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" shell settings put global transition_animation_scale 0 >/dev/null 2>&1 || true
  "$adb_bin" -s "$serial" shell settings put global animator_duration_scale 0 >/dev/null 2>&1 || true
}

# Ensures an Android emulator/device is online; boots AVD `$2` (default `Pixel_10`) headless if none.
nv_android_ensure_emulator() {
  local sdk_dir="$1"
  local avd="${2:-Pixel_10}"
  local adb_bin="$sdk_dir/platform-tools/adb"
  local emu_bin="$sdk_dir/emulator/emulator"
  NV_ANDROID_WE_BOOTED_EMU=0
  NV_ANDROID_EMU_PID=""
  NV_ANDROID_EMU_LOG=""
  NV_ANDROID_USE_APKSIM=0

  local runner="${NV_ANDROID_RUNNER:-adb}"
  if [ "$runner" = "apksim" ]; then
    if ! nv_android_find_apksim_cli >/dev/null; then
      echo "error: NV_ANDROID_RUNNER=apksim requested but 'android' CLI or host (macOS arm64 / Linux x86_64) is unavailable" >&2
      return 1
    fi
    NV_ANDROID_USE_APKSIM=1
    return 0
  fi

  local serial="${ANDROID_SERIAL:-}"
  if [ -z "$serial" ]; then
    serial="$("$adb_bin" devices | awk '$2 == "device" { print $1; exit }')"
  fi
  if [ -n "$serial" ]; then
    NV_ANDROID_SERIAL="$serial"
    nv_android_wake_emulator "$adb_bin" "$NV_ANDROID_SERIAL"
    return 0
  fi
  if [ "$runner" = "auto" ] && nv_android_find_apksim_cli >/dev/null; then
    echo "No online adb device; using 'android apksim' fast-path (NV_ANDROID_RUNNER=auto)..."
    NV_ANDROID_USE_APKSIM=1
    return 0
  fi
  if [ ! -x "$emu_bin" ]; then
    echo "error: Android emulator binary not found at $emu_bin" >&2
    return 1
  fi
  NV_ANDROID_EMU_LOG="$(mktemp "${TMPDIR:-/tmp}/nv-android-emu-${avd}.XXXXXX.log")"
  echo "Booting Android Emulator AVD '$avd' headless..."
  "$emu_bin" -avd "$avd" -no-window -no-audio -no-boot-anim -no-snapshot-save -gpu swiftshader_indirect \
    >"$NV_ANDROID_EMU_LOG" 2>&1 &
  NV_ANDROID_EMU_PID=$!
  NV_ANDROID_WE_BOOTED_EMU=1

  local elapsed=0
  local timeout_sec="${NV_ANDROID_EMU_BOOT_TIMEOUT_SEC:-180}"
  while [ "$elapsed" -lt "$timeout_sec" ]; do
    serial="$("$adb_bin" devices | awk '$2 == "device" { print $1; exit }')"
    if [ -n "$serial" ]; then
      local completed
      completed="$("$adb_bin" -s "$serial" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r\n' || true)"
      if [ "$completed" = "1" ]; then
        NV_ANDROID_SERIAL="$serial"
        nv_android_wake_emulator "$adb_bin" "$NV_ANDROID_SERIAL"
        echo "Android Emulator '$avd' ready on $NV_ANDROID_SERIAL (${elapsed}s)"
        return 0
      fi
    fi
    if ! kill -0 "$NV_ANDROID_EMU_PID" 2>/dev/null; then
      echo "error: Android Emulator '$avd' exited before boot completed" >&2
      tail -n 40 "$NV_ANDROID_EMU_LOG" >&2 || true
      return 1
    fi
    sleep 2
    elapsed=$((elapsed + 2))
  done
  echo "error: timed out after ${timeout_sec}s waiting for Android Emulator '$avd'" >&2
  tail -n 40 "$NV_ANDROID_EMU_LOG" >&2 || true
  return 1
}

nv_android_shutdown_emulator() {
  local sdk_dir="$1"
  local adb_bin="$sdk_dir/platform-tools/adb"
  if [ "${NV_ANDROID_WE_BOOTED_EMU:-0}" -eq 1 ]; then
    if [ -n "${NV_ANDROID_SERIAL:-}" ] && [ -x "$adb_bin" ]; then
      "$adb_bin" -s "$NV_ANDROID_SERIAL" emu kill >/dev/null 2>&1 || true
    fi
    if [ -n "${NV_ANDROID_EMU_PID:-}" ]; then
      local i
      for i in 1 2 3 4 5; do
        kill -0 "$NV_ANDROID_EMU_PID" 2>/dev/null || break
        sleep 1
      done
      if kill -0 "$NV_ANDROID_EMU_PID" 2>/dev/null; then
        kill "$NV_ANDROID_EMU_PID" >/dev/null 2>&1 || true
        for i in 1 2 3; do
          kill -0 "$NV_ANDROID_EMU_PID" 2>/dev/null || break
          sleep 1
        done
      fi
      if kill -0 "$NV_ANDROID_EMU_PID" 2>/dev/null; then
        kill -9 "$NV_ANDROID_EMU_PID" >/dev/null 2>&1 || true
      fi
      wait "$NV_ANDROID_EMU_PID" >/dev/null 2>&1 || true
      NV_ANDROID_EMU_PID=""
    fi
    NV_ANDROID_WE_BOOTED_EMU=0
  fi
  if [ -n "${NV_ANDROID_EMU_LOG:-}" ]; then
    rm -f "$NV_ANDROID_EMU_LOG"
    NV_ANDROID_EMU_LOG=""
  fi
}

# Cross-compiles `libnv_runtime.a`, `libnativeview_image.so`, and `libnv_android_shell.so` for `$3` (`arm64-v8a`).
nv_android_build_shell_libs() {
  local repo_root="$1"
  local sdk_dir="$2"
  local abi="$3"
  local out_jni_abi_dir="$4"
  local min_sdk="${5:-24}"

  local ndk_root host_tag triple clang_prefix
  ndk_root="$(nv_android_find_ndk "$sdk_dir")"
  host_tag="$(nv_android_ndk_host_tag)"
  case "$abi" in
    arm64-v8a) triple="aarch64-linux-android"; clang_prefix="aarch64-linux-android${min_sdk}" ;;
    x86_64) triple="x86_64-linux-android"; clang_prefix="x86_64-linux-android${min_sdk}" ;;
    *) echo "error: unsupported Android ABI '$abi'" >&2; return 1 ;;
  esac

  local bin_dir="$ndk_root/toolchains/llvm/prebuilt/$host_tag/bin"
  local cc="$bin_dir/${clang_prefix}-clang"
  local cxx="$bin_dir/${clang_prefix}-clang++"
  local ar="$bin_dir/llvm-ar"
  local target_root="${CARGO_TARGET_DIR:-$repo_root/target}"
  local triple_up
  triple_up="$(printf '%s' "$triple" | tr '[:lower:]-' '[:upper:]_')"

  echo "==> Building nativeview-runtime + nativeview-image + libnv_android_shell.so ($abi)..."
  env \
    RUSTC_WRAPPER= \
    CARGO_INCREMENTAL=0 \
    "CC_${triple//-/_}=$cc" \
    "CXX_${triple//-/_}=$cxx" \
    "AR_${triple//-/_}=$ar" \
    "CARGO_TARGET_${triple_up}_LINKER=$cc" \
    cargo rustc --locked -p nativeview-runtime --lib --crate-type staticlib --target "$triple" --manifest-path "$repo_root/Cargo.toml"

  env \
    RUSTC_WRAPPER= \
    CARGO_INCREMENTAL=0 \
    "CC_${triple//-/_}=$cc" \
    "CXX_${triple//-/_}=$cxx" \
    "AR_${triple//-/_}=$ar" \
    "CARGO_TARGET_${triple_up}_LINKER=$cc" \
    cargo rustc --locked -p nativeview-image --features c-api --lib --crate-type cdylib --target "$triple" --manifest-path "$repo_root/Cargo.toml" -- -C link-arg=-Wl,-soname,libnativeview_image.so

  local rt_lib="$target_root/$triple/debug/libnv_runtime.a"
  local img_so="$target_root/$triple/debug/libnativeview_image.so"
  local build_dir="$target_root/nv-hosts/android-shell-${abi}-debug"
  local gen_args=()
  if command -v ninja >/dev/null 2>&1; then gen_args=(-G Ninja); fi

  cmake -S "$repo_root/packages/core/host-java/jni" -B "$build_dir" \
    "${gen_args[@]}" \
    "-DCMAKE_TOOLCHAIN_FILE=$ndk_root/build/cmake/android.toolchain.cmake" \
    "-DANDROID_ABI=$abi" \
    "-DANDROID_PLATFORM=android-${min_sdk}" \
    -DCMAKE_BUILD_TYPE=Debug \
    -DNV_SKIP_CODEGEN=ON \
    "-DNV_RUNTIME_PREBUILT_LIB=$rt_lib" \
    "-DNV_IMAGE_CACHE_PREBUILT_LIB=$img_so"
  cmake --build "$build_dir" --target nv_android_shell --parallel

  mkdir -p "$out_jni_abi_dir"
  cp "$build_dir/libnv_android_shell.so" "$out_jni_abi_dir/libnv_android_shell.so"
  cp "$img_so" "$out_jni_abi_dir/libnativeview_image.so"
}

# Usage: nv_android_kit_e2e_run <repo_root> <kit_label> <app_id> <java_src_dir> <kit_jni_dir> <embed_card_so>
nv_android_kit_e2e_run() {
  local repo_root="$1"
  local kit_label="$2"
  local app_id="$3"
  local java_src_dir="$4"
  local kit_jni_dir="$5"
  local embed_card_so="$6"

  local sdk_dir java_home adb_bin serial="" android_cli="" use_apksim=0
  sdk_dir="$(nv_android_find_sdk)"
  java_home="$(nv_android_find_java_home)"
  adb_bin="$sdk_dir/platform-tools/adb"

  local runner="${NV_ANDROID_RUNNER:-adb}"
  if [ "$runner" = "apksim" ] || [ "${NV_ANDROID_USE_APKSIM:-0}" -eq 1 ]; then
    android_cli="$(nv_android_find_apksim_cli)" || {
      echo "error: NV_ANDROID_RUNNER=apksim requested but 'android' CLI or host is unavailable" >&2
      return 1
    }
    use_apksim=1
  else
    if [ ! -x "$adb_bin" ]; then
      echo "error: adb not found at $adb_bin" >&2
      return 1
    fi
    serial="${ANDROID_SERIAL:-}"
    if [ -z "$serial" ]; then
      serial="$("$adb_bin" devices | awk '$2 == "device" { print $1; exit }')"
    fi
    if [ -z "$serial" ]; then
      if [ "$runner" = "auto" ] && android_cli="$(nv_android_find_apksim_cli)"; then
        use_apksim=1
      else
        echo "error: no booted Android device/emulator found via 'adb devices' (boot an AVD first or set NV_ANDROID_RUNNER=apksim)" >&2
        return 1
      fi
    fi
  fi

  local abi
  if [ "$use_apksim" -eq 1 ]; then
    abi="$(nv_android_apksim_abi)"
    echo "${kit_label} Android apksim E2E: cli=$android_cli abi=$abi"
  else
    abi="$("$adb_bin" -s "$serial" shell getprop ro.product.cpu.abi | tr -d '\r\n')"
    echo "${kit_label} Android Emulator E2E: serial=$serial abi=$abi"
  fi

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
  if [ "$use_apksim" -eq 1 ]; then
    trap 'rm -rf "$tmp_dir"' RETURN
  else
    trap 'rm -rf "$tmp_dir"; "$adb_bin" -s "$serial" uninstall "$app_id" >/dev/null 2>&1 || true' RETURN
  fi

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

  local timeout_sec="${NV_ANDROID_E2E_TIMEOUT_SEC:-45}"
  local elapsed=0
  local result_line=""

  if [ "$use_apksim" -eq 1 ]; then
    local apksim_log="$tmp_dir/apksim.log"
    ANDROID_CLI_APKSIM=1 "$android_cli" apksim -- "$apk" --headless --fresh --timeout "$timeout_sec" \
      -- --es kit_label "$kit_label" --es lib_name "embed_card" >"$apksim_log" 2>&1 &
    local apksim_pid=$!
    while [ "$elapsed" -lt "$timeout_sec" ]; do
      result_line="$(grep 'NV_ANDROID_KIT_E2E_RESULT:' "$apksim_log" | tail -n 1 || true)"
      if [ -n "$result_line" ] || ! kill -0 "$apksim_pid" 2>/dev/null; then
        break
      fi
      sleep 1
      elapsed=$((elapsed + 1))
    done
    if kill -0 "$apksim_pid" 2>/dev/null; then
      ANDROID_CLI_APKSIM=1 "$android_cli" apksim -- ctl "$app_id" quit >/dev/null 2>&1 || true
      kill "$apksim_pid" >/dev/null 2>&1 || true
    fi
    wait "$apksim_pid" >/dev/null 2>&1 || true
    if [ -z "$result_line" ]; then
      result_line="$(grep 'NV_ANDROID_KIT_E2E_RESULT:' "$apksim_log" | tail -n 1 || true)"
    fi
    if [ -z "$result_line" ]; then
      echo "error: timed out after ${timeout_sec}s waiting for NV_ANDROID_KIT_E2E_RESULT (apksim)" >&2
      tail -n 80 "$apksim_log" >&2 || true
      return 1
    fi
  else
    "$adb_bin" -s "$serial" uninstall "$app_id" >/dev/null 2>&1 || true
    "$adb_bin" -s "$serial" install -r "$apk"
    "$adb_bin" -s "$serial" logcat -c
    "$adb_bin" -s "$serial" shell am start -W -n "$app_id/io.github.nativeview.kite2e.ProbeActivity" \
      --es kit_label "$kit_label" --es lib_name "embed_card"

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
  fi

  local payload="${result_line#*NV_ANDROID_KIT_E2E_RESULT: }"
  echo "${kit_label} Android Emulator E2E result: $payload"
  if ! printf '%s\n' "$payload" | grep -q '"status":"PASS"'; then
    echo "error: ${kit_label} Android Emulator E2E FAILED" >&2
    return 1
  fi
  echo "==> ${kit_label} Android Emulator E2E PASSED."
}
