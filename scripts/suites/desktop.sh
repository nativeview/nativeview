# shellcheck shell=bash
# Native C++ modules, OS modules, and Windows/Qt6/GTK4 desktop host suite definitions.

# Runs a command that may open windows, on a virtual display when a Linux machine has none. That
# session also gets a D-Bus of its own: Qt and GTK post accessibility events only with one.
with_display() {
  local -x LSAN_OPTIONS="suppressions=$REPO_ROOT/cxx/lsan.supp:print_suppressions=0"
  if [ "$OS_NAME" = "Linux" ] && [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && command -v xvfb-run >/dev/null 2>&1; then
    local -a session=()
    ! command -v dbus-run-session >/dev/null 2>&1 || session=(dbus-run-session --)
    QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 ${session[@]+"${session[@]}"} xvfb-run -a "$@"
  else
    "$@"
  fi
}

# Native C++ / Apple module suites under AddressSanitizer / UBSan: every CMake project of a module
# that declares a CTest and builds on this OS. Projects whose only test is the generated client's
# (`cxx/tests/client.cpp`) are left to `module_sdk_run_cxx`, which compiles and runs those.
native_modules() {
  local file dir
  while IFS= read -r file; do
    grep -qE '^ *(add_test|nv_add_module_test)\(' "$REPO_ROOT/$file" || continue
    dir="${file%/CMakeLists.txt}"
    case "$dir" in
      packages/modules/http/cxx) case "$OS_NAME" in MINGW*|MSYS*|CYGWIN*) continue ;; esac ;; # a POSIX loopback server
      */cxx) [ -n "$(find "$REPO_ROOT/$dir" -path '*/tests/*.c*' ! -name 'client.cpp' -print -quit)" ] || continue ;;
      */apple) [ "$OS_NAME" = "Darwin" ] || continue ;;
      */linux/*) [ "$OS_NAME" = "Linux" ] || continue ;;
      */gtk) pkg-config --exists gtk4 2>/dev/null || { echo "note: skipping $dir (gtk4 not found)" >&2; continue; } ;;
      */qt) command -v qmake6 >/dev/null 2>&1 || { echo "note: skipping $dir (Qt 6 not found)" >&2; continue; } ;;
      */windows) case "$OS_NAME" in MINGW*|MSYS*|CYGWIN*) ;; *) continue ;; esac ;;
      */android/*) continue ;; # suite_android_jni_host
      packages/modules/http) case "$OS_NAME" in MINGW*|MSYS*|CYGWIN*) ;; *) continue ;; esac ;; # WinHTTP
    esac
    printf '%s\n' "${dir#packages/}"
  done < <(git -C "$REPO_ROOT" ls-files 'packages/modules/*CMakeLists.txt' 'packages/framework/*CMakeLists.txt' | grep -v /example/)
}

suite_native_modules() {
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
    attempt native_module_ctest "$mod" "${san[@]}"
  done
}

# Builds the native test project `packages/$1` and runs its CTest; further args go to CMake.
native_module_ctest() {
  local mod="$1"
  shift
  cmake_build_host "packages/$mod" "$mod" -DNV_HOST_CXX_BUILD_TESTS=OFF -DNV_SKIP_CODEGEN=ON "$@" &&
    with_display ctest --test-dir "$BUILD_ROOT/$mod" --no-tests=error --output-on-failure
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

# Configures + builds the desktop C++ host `hosts/$1` in `$BUILD_ROOT/$2` and runs its CTest with the
# live kitchen-sink `cdylib` test required (built here; never skipped silently). Further args go to
# CMake.
run_desktop_host_ctest() {
  local host="$1" build="$2"
  shift 2
  cmake_build_host "hosts/$host" "$build" "$@" || return 1
  build_host_cdylibs || return 1
  if [ ! -f "$KITCHEN_SINK_DYLIB" ]; then
    echo "error: expected kitchen-sink dylib at $KITCHEN_SINK_DYLIB" >&2
    return 1
  fi
  NV_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    with_display ctest --test-dir "$BUILD_ROOT/$build" --output-on-failure
}

suite_windows_host() {
  attempt cmake_build_host packages/backends/windows backend-windows-standalone -DNV_MODULES=""
  attempt run_desktop_host_ctest windows-shell windows-shell
  attempt run_desktop_host_ctest windows-shell windows-shell-nomod -DNV_MODULES=""
}

# GCC `-Wall -Wextra -Werror` build of every Windows host target (Direct2D renderer, UIA, OS
# modules, tests): GCC-only diagnostics the MSVC job never reports. Compile + link only (callers
# require ninja, so `CMAKE_GEN_ARGS` selects it).
suite_windows_mingw_cross() {
  attempt cmake_build_host packages/backends/windows backend-windows-mingw \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
    -DNV_MODULES=""
  attempt cmake_build_host hosts/windows-shell windows-shell-mingw \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake"
  attempt cmake_build_host hosts/windows-shell windows-shell-mingw-nomod \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
    -DNV_MODULES=""
  attempt cmake_build_host packages/modules/http http-windows-mingw \
    -DCMAKE_TOOLCHAIN_FILE="$REPO_ROOT/cxx/cmake/toolchains/mingw-w64-x86_64.cmake"
}

suite_qt6_host() {
  attempt cmake_build_host packages/backends/qt backend-qt-standalone -DNV_MODULES=""
  # `qt_shell_test` / `qt_quick_test` set their own offscreen platform.
  attempt run_desktop_host_ctest qt-shell qt-shell
  attempt run_desktop_host_ctest qt-shell qt-shell-nomod -DNV_MODULES=""
}

suite_gtk4_host() {
  attempt cmake_build_host packages/backends/gtk backend-gtk-standalone -DNV_MODULES=""
  attempt run_desktop_host_ctest gtk-shell gtk-shell
  attempt run_desktop_host_ctest gtk-shell gtk-shell-nomod -DNV_MODULES=""
}
