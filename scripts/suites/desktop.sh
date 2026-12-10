# shellcheck shell=bash
# Native C++ modules, OS modules, and Windows/Qt6/GTK4 desktop host suite definitions.

# Native C++ / Apple module suites under AddressSanitizer / UBSan.
native_modules() {
  echo assets/cxx
  echo camera/cxx
  echo canvas/cxx
  echo charts/cxx
  echo gpu-canvas/cxx
  echo image/cxx
  echo media-fit/cxx
  echo notifications/cxx
  [ "$OS_NAME" != "Darwin" ] || echo camera/apple
}

build_native_modules() {
  local san=(-DCMAKE_BUILD_TYPE=Debug) mod
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *)
      san+=("-DCMAKE_CXX_FLAGS=-fsanitize=address,undefined -fno-sanitize-recover=all"
        "-DCMAKE_OBJCXX_FLAGS=-fsanitize=address,undefined -fno-sanitize-recover=all"
        "-DCMAKE_EXE_LINKER_FLAGS=-fsanitize=address,undefined")
      ;;
  esac
  for mod in $(native_modules); do
    cmake_build_host "packages/modules/$mod" "modules/$mod" -DNV_HOST_CXX_BUILD_TESTS=OFF "${san[@]}" || return 1
  done
}

suite_native_modules() {
  local mod
  build_native_modules
  for mod in $(native_modules); do
    ctest --test-dir "$BUILD_ROOT/modules/$mod" --output-on-failure
  done
}

# Shared OS-module C-ABI bundle (`libnv_os_modules` + `nv_os_modules_c_api_test`) used by
# Flutter `dart:ffi` and non-C++ hosts.
build_os_modules() {
  cmake_build_host cxx/os-modules os-modules -DCMAKE_BUILD_TYPE=Debug -DNV_HOST_CXX_BUILD_TESTS=OFF
}

suite_os_modules() {
  build_os_modules
  ctest --test-dir "$BUILD_ROOT/os-modules" --output-on-failure
}

# Configures + builds a desktop C++ host (`hosts/<name>`) and runs its CTest with the live
# kitchen-sink `cdylib` test required (built here; never skipped silently). Extra args prefix
# ctest (e.g. `xvfb-run -a`).
run_desktop_host_ctest() {
  local name="$1"
  shift
  local build_dir="$BUILD_ROOT/$name"
  cmake_build_host "hosts/$name" "$name" || return 1
  build_host_cdylibs || return 1
  if [ ! -f "$KITCHEN_SINK_DYLIB" ]; then
    echo "error: expected kitchen-sink dylib at $KITCHEN_SINK_DYLIB" >&2
    return 1
  fi
  NV_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    ${1+"$@"} ctest --test-dir "$build_dir" --output-on-failure
}

suite_windows_host() {
  cmake_build_host packages/backends/windows backend-windows-standalone -DNV_MODULES="" || return 1
  run_desktop_host_ctest windows-shell || return 1
  cmake_build_host hosts/windows-shell windows-shell-nomod -DNV_MODULES="" || return 1
  NV_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    ctest --test-dir "$BUILD_ROOT/windows-shell-nomod" --output-on-failure
}

# GCC `-Wall -Wextra -Werror` build of every Windows host target (Direct2D renderer, UIA, OS
# modules, tests): GCC-only diagnostics the MSVC job never reports. Compile + link only (callers
# require ninja, so `CMAKE_GEN_ARGS` selects it).
suite_windows_mingw_cross() {
  cmake_build_host packages/backends/windows backend-windows-mingw \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
    -DNV_MODULES="" || return 1
  cmake_build_host hosts/windows-shell windows-shell-mingw \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" || return 1
  cmake_build_host hosts/windows-shell windows-shell-mingw-nomod \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
    -DNV_MODULES=""
}

suite_qt6_host() {
  cmake_build_host packages/backends/qt backend-qt-standalone -DNV_MODULES="" || return 1
  # `qt_shell_test` / `qt_quick_test` set their own offscreen platform.
  run_desktop_host_ctest qt-shell || return 1
  cmake_build_host hosts/qt-shell qt-shell-nomod -DNV_MODULES="" || return 1
  NV_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    ctest --test-dir "$BUILD_ROOT/qt-shell-nomod" --output-on-failure
}

suite_gtk4_host() {
  cmake_build_host packages/backends/gtk backend-gtk-standalone -DNV_MODULES="" || return 1
  local prefix=()
  if [ "$OS_NAME" = "Linux" ] && [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && command -v xvfb-run >/dev/null 2>&1; then
    prefix=(xvfb-run -a)
  fi
  run_desktop_host_ctest gtk-shell "${prefix[@]}" || return 1
  cmake_build_host hosts/gtk-shell gtk-shell-nomod -DNV_MODULES="" || return 1
  NV_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    "${prefix[@]}" ctest --test-dir "$BUILD_ROOT/gtk-shell-nomod" --output-on-failure
}
