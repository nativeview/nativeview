# shellcheck shell=bash
# Android JNI, Android Compose, and Flutter plugin suite definitions for `scripts/check-all.sh`.

suite_android_jni_host() {
  local build_dir="$BUILD_ROOT/host-java-jni"
  JAVA_HOME="$DETECTED_JAVA_HOME" cmake_build_host packages/core/host-java/jni host-java-jni
  JAVA_HOME="$DETECTED_JAVA_HOME" ctest --test-dir "$build_dir" --output-on-failure
  JAVA_HOME="$DETECTED_JAVA_HOME" cmake_build_host packages/modules/widgets/android/jni widgets-jni
  JAVA_HOME="$DETECTED_JAVA_HOME" ctest --test-dir "$BUILD_ROOT/widgets-jni" --no-tests=error --output-on-failure
}

suite_android_compose_kit() {
  _msdk_ensure_live_libs || return 1
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" _msdk_ensure_android_shell_lib || return 1
  NV_REQUIRE_LIVE_TESTS=1 \
    JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$REPO_ROOT/scripts/test-android.sh" --no-daemon --console=plain
}

# Live runtime widget tests need libnv_runtime + the kitchen sink; the export fixture's generated
# widget (gitignored `test/generated/`) is analyzed against the plugin API, then removed.
suite_flutter_plugin() {
  local generated="$REPO_ROOT/packages/backends/flutter/test/generated"
  host_runtime_ffi_libs || return 1
  local os_mod_lib=""
  case "$OS_NAME" in
    Darwin) os_mod_lib="$BUILD_ROOT/os-modules/libnv_os_modules.dylib" ;;
    MINGW*|MSYS*|CYGWIN*) os_mod_lib="$BUILD_ROOT/os-modules/nv_os_modules.dll" ;;
    *) os_mod_lib="$BUILD_ROOT/os-modules/libnv_os_modules.so" ;;
  esac
  if [ ! -f "$os_mod_lib" ]; then
    build_os_modules || return 1
  fi
  rm -rf "$BUILD_ROOT/flutter-export" "$generated"
  cargo run --locked -q -p nativeview-cli -- codegen export "$REPO_ROOT/packages/backends/flutter/test/fixtures/export_spec.rs" \
    --target flutter --out "$BUILD_ROOT/flutter-export" || return 1
  mkdir -p "$generated"
  cp "$BUILD_ROOT"/flutter-export/flutter/*.generated.dart "$generated/"
  local status=0
  # `&&`, not `set -e`: errexit is ignored inside a subshell that is the left side of `||`.
  (cd "$REPO_ROOT/packages/backends/flutter" && flutter pub get && flutter analyze --fatal-infos && flutter test) || status=1
  if [ "$status" -eq 0 ]; then
    (cd "$REPO_ROOT/packages/packs/standard-flutter" && NV_OS_MODULES_LIB="$os_mod_lib" flutter pub get && flutter analyze --fatal-infos && NV_OS_MODULES_LIB="$os_mod_lib" flutter test) || status=1
  fi
  if [ "$status" -eq 0 ] && command -v dart >/dev/null 2>&1; then
    local cap
    for cap in blur camera canvas charts clipboard date-text filesystem gauge haptics image linking media-fit progress secure-store svg system-env text-input toggle video webview; do
      (cd "$REPO_ROOT/packages/modules/$cap/dart" && (dart pub get --offline || dart pub get) && dart analyze --fatal-infos && dart test) || status=1
    done
  fi
  if [ "$status" -eq 0 ]; then
    local fcap
    for fcap in blur camera canvas charts date-text gauge image progress svg text-input toggle video webview; do
      (cd "$REPO_ROOT/packages/modules/$fcap/flutter" && (flutter pub get --offline || flutter pub get) && flutter analyze --fatal-infos && flutter test) || status=1
    done
  fi
  if [ "$status" -eq 0 ] && [ "$OS_NAME" = "Darwin" ]; then
    "$REPO_ROOT/scripts/test-flutter-darwin.sh" || status=1
  fi
  rm -rf "$generated"
  cleanup_flutter_build_dirs
  return "$status"
}
