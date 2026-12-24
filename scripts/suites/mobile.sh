# shellcheck shell=bash
# Android JNI, Android Compose, and Flutter plugin suite definitions for `scripts/check-all.sh`.

suite_android_jni_host() {
  attempt jni_ctest packages/core/host-java/jni host-java-jni
  attempt jni_ctest packages/modules/widgets/android/jni widgets-jni
}

# Builds the JNI project `$1` in `$BUILD_ROOT/$2` and runs its CTest.
jni_ctest() {
  JAVA_HOME="$DETECTED_JAVA_HOME" cmake_build_host "$1" "$2" &&
    JAVA_HOME="$DETECTED_JAVA_HOME" ctest --test-dir "$BUILD_ROOT/$2" --no-tests=error --output-on-failure
}

suite_android_compose_kit() {
  _msdk_ensure_live_libs || return 1
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" _msdk_ensure_android_shell_lib || return 1
  NV_REQUIRE_LIVE_TESTS=1 \
    JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$REPO_ROOT/scripts/test-android.sh" --no-daemon --console=plain --continue
}

# Live runtime widget tests need libnv_runtime + the kitchen sink; the export fixture's generated
# widget (gitignored `test/generated/`) is analyzed against the plugin API, then removed.
# Analyzes and tests the package in directory `$2` with tool `$1` (`flutter` or `dart`). The tests also
# run when the analysis finds something. Hints do not fail it: the installed SDK decides which there
# are, and a new release of it must not turn the check red. Warnings do.
dart_package_check() (
  cd "$REPO_ROOT/$2" || return 1
  local rc=0
  "$1" pub get --offline || "$1" pub get || { echo "error: step failed: $1 pub get in $2" >&2; return 1; }
  if [ "$1" = flutter ]; then flutter analyze --no-fatal-infos; else dart analyze; fi ||
    { echo "error: step failed: $1 analyze in $2" >&2; rc=1; }
  "$1" test || { echo "error: step failed: $1 test in $2" >&2; rc=1; }
  return "$rc"
)

suite_flutter_plugin() {
  local generated="$REPO_ROOT/packages/backends/flutter/test/generated"
  host_runtime_ffi_libs || return 1
  # `packages/packs/standard-flutter` mounts the docs site.
  (cd "$REPO_ROOT" && cargo build --locked -p nativeview-docs-site-cdylib) || return 1
  export NV_DOCS_SITE_LIB="${NV_KITCHEN_SINK_LIB/example_kitchen_sink/docs_site_cdylib}"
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
  export NV_OS_MODULES_LIB="$os_mod_lib"
  dart_package_check flutter packages/backends/flutter || status=1
  dart_package_check flutter packages/packs/standard-flutter || status=1
  if command -v dart >/dev/null 2>&1; then
    local cap
    for cap in blur camera canvas charts clipboard date-text filesystem gauge haptics image linking media-fit progress secure-store svg system-env text-input toggle video webview; do
      dart_package_check dart "packages/modules/$cap/dart" || status=1
    done
  fi
  local fcap
  for fcap in blur camera canvas charts date-text gauge image progress svg text-input toggle video webview; do
    dart_package_check flutter "packages/modules/$fcap/flutter" || status=1
  done
  if [ "$OS_NAME" = "Darwin" ]; then
    "$REPO_ROOT/scripts/test-flutter-darwin.sh" || { echo "error: step failed: test-flutter-darwin.sh" >&2; status=1; }
  fi
  rm -rf "$generated"
  cleanup_flutter_build_dirs
  return "$status"
}
