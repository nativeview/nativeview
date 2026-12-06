#!/usr/bin/env bash
set -euo pipefail

# Unified local verification runner for native-view-engine.
# Builds all CMake/Swift artifacts inside a temporary directory and cleans up
# on exit so the git working tree remains clean.

usage() {
  cat <<'EOF'
Usage: scripts/check-all.sh [OPTIONS]

Options:
  --quick            Pre-landing gate (a few minutes warm): arch invariants, ast-grep, codegen
                     parity, ABI checks, host-cxx/ts runtimes, cargo-deny, Clippy, workspace
                     tests, Python tests; plus every platform suite whose owned paths the diff
                     vs --base touches (scripts/check-select.sh `suite_paths`). The full gate
                     (no --quick) and CI run everything.
  --with IDS         With --quick: also run these platform suites (comma-separated ids from
                     `suite_paths`, e.g. android,swiftui; `all` = everything)
  --base REF         Diff base for --quick suite selection (default: origin/main)
  --no-cache         Run every stage, even when it passed before for the same worktree
                     content, toolchain and environment (scripts/check-cache.sh)
  -h, --help         Show this help message

Environment:
  NV_CHROME_BIN       Optional Chrome/Chromium binary path for Web WASM E2E (CDP)
EOF
}

QUICK_MODE=0
WITH_SUITES=""
DIFF_BASE="origin/main"
NO_CACHE=0

while [ $# -gt 0 ]; do
  case "$1" in
    --quick)
      QUICK_MODE=1
      shift
      ;;
    --no-cache)
      NO_CACHE=1
      shift
      ;;
    --with|--base)
      if [ $# -lt 2 ]; then
        echo "error: $1 needs a value" >&2
        exit 2
      fi
      if [ "$1" = "--with" ]; then WITH_SUITES="$2"; else DIFF_BASE="$2"; fi
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done


REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OS_NAME="$(uname -s)"
# Where cargo writes: a per-worktree `CARGO_TARGET_DIR` (docs/iteration-speed.md) or `<repo>/target`.
CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
# Build outputs (CMake / SwiftPM dirs) persist under the target dir so a re-run is incremental
# (Ninja + ccache) instead of configuring and compiling from scratch. A second gate running in the
# same worktree meanwhile gets a throwaway directory.
BUILD_ROOT_PERSISTENT=0
mkdir -p "$CARGO_TARGET_ROOT"
# An flock(2) on fd 9, which this shell (and every build it starts) keeps open: atomic, and the
# kernel drops it however the gate ends (SIGKILL and power loss included), so it never goes stale.
# Without `fcntl` (Windows Python) every gate builds in a temp dir.
exec 9>>"$CARGO_TARGET_ROOT/nv-check-build.flock"
if python3 -c 'import fcntl; fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB)' 2>/dev/null; then
  BUILD_ROOT="$CARGO_TARGET_ROOT/nv-check-build"
  BUILD_ROOT_PERSISTENT=1
  mkdir -p "$BUILD_ROOT"
else
  echo "note: another gate holds $CARGO_TARGET_ROOT/nv-check-build; building in a temp dir" >&2
  BUILD_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/nv-check-all.XXXXXX")"
fi
FLUTTER_BUILD_DIRS=("$REPO_ROOT/packages/backends/flutter/build")
for _pkg_dir in "$REPO_ROOT"/packages/packs/* "$REPO_ROOT"/packages/modules/*/flutter; do
  if [ -f "$_pkg_dir/pubspec.yaml" ]; then
    FLUTTER_BUILD_DIRS+=("$_pkg_dir/build")
  fi
done
FLUTTER_BUILD_EXISTED=()
for _bdir in "${FLUTTER_BUILD_DIRS[@]}"; do
  if [ -d "$_bdir" ]; then
    FLUTTER_BUILD_EXISTED+=(1)
  else
    FLUTTER_BUILD_EXISTED+=(0)
  fi
done

cleanup_flutter_build_dirs() {
  local _i=0
  while [ "$_i" -lt "${#FLUTTER_BUILD_DIRS[@]}" ]; do
    if [ "${FLUTTER_BUILD_EXISTED[$_i]}" -eq 0 ] && [ -d "${FLUTTER_BUILD_DIRS[$_i]}" ]; then
      rm -rf "${FLUTTER_BUILD_DIRS[$_i]}"
    fi
    _i=$((_i + 1))
  done
}

cleanup() {
  # Background-lane suites (scripts/check-select.sh) must not outlive their BUILD_ROOT.
  [ -z "${BG_PIDS+x}" ] || [ "${#BG_PIDS[@]}" -eq 0 ] || kill "${BG_PIDS[@]}" 2>/dev/null || true
  if [ "$BUILD_ROOT_PERSISTENT" -eq 1 ]; then
    rm -f "$BUILD_ROOT"/bg-*.log*
  else
    rm -rf "$BUILD_ROOT"
  fi
  cleanup_flutter_build_dirs
}
trap cleanup EXIT

case "$OS_NAME" in
  Darwin)
    KITCHEN_SINK_DYLIB="$CARGO_TARGET_ROOT/debug/libnativeview_example_kitchen_sink.dylib"
    STUDIO_DYLIB="$CARGO_TARGET_ROOT/debug/libnativeview_studio_workspace.dylib"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    KITCHEN_SINK_DYLIB="$CARGO_TARGET_ROOT/debug/nativeview_example_kitchen_sink.dll"
    STUDIO_DYLIB="$CARGO_TARGET_ROOT/debug/nativeview_studio_workspace.dll"
    ;;
  *)
    KITCHEN_SINK_DYLIB="$CARGO_TARGET_ROOT/debug/libnativeview_example_kitchen_sink.so"
    STUDIO_DYLIB="$CARGO_TARGET_ROOT/debug/libnativeview_studio_workspace.so"
    ;;
esac

CMAKE_GEN_ARGS=()
if command -v ninja >/dev/null 2>&1; then
  CMAKE_GEN_ARGS=(-G Ninja)
fi

# Parallel indexed arrays for Bash 3.2 compatibility (macOS default /bin/bash).
SUITE_NAMES=()
SUITE_STATUSES=()
SUITE_DURATIONS=()
SUITE_NOTES=()
PASS_COUNT=0
SKIP_COUNT=0
FAIL_COUNT=0

banner() {
  printf '\n========================================================================\n'
  printf '  %s\n' "$1"
  printf '========================================================================\n'
}

record_result() {
  local name="$1"
  local status="$2"
  local duration="$3"
  local note="$4"
  SUITE_NAMES+=("$name")
  SUITE_STATUSES+=("$status")
  SUITE_DURATIONS+=("$duration")
  SUITE_NOTES+=("$note")
  case "$status" in
    PASS) PASS_COUNT=$((PASS_COUNT + 1)) ;;
    SKIP) SKIP_COUNT=$((SKIP_COUNT + 1)) ;;
    FAIL) FAIL_COUNT=$((FAIL_COUNT + 1)) ;;
  esac
}

run_suite() {
  local name="$1"
  local fn="$2"
  local note="${3:-}"
  if stage_cached "$name"; then
    record_result "$name" "PASS" "cached" "$note"
    return 0
  fi
  banner "$name"
  local start_s="$SECONDS"
  local rc=0
  set +e
  # A tracked job, so a signal to the gate reaches it (and its builds) through `on_gate_signal`.
  (
    set -euo pipefail
    "$fn"
  ) &
  SUITE_PID=$!
  wait "$SUITE_PID"
  rc=$?
  SUITE_PID=""
  set -e
  local elapsed=$((SECONDS - start_s))
  if [ "$rc" -eq 0 ]; then
    record_result "$name" "PASS" "${elapsed}s" "$note"
    stage_passed "$name"
  else
    record_result "$name" "FAIL" "${elapsed}s" "exit code $rc"
  fi
}

skip_suite() {
  local name="$1"
  local reason="$2"
  banner "$name [SKIP]"
  printf 'Skipping %s: %s\n' "$name" "$reason"
  record_result "$name" "SKIP" "-" "$reason"
}

# shellcheck source=scripts/check-suites.sh
source "$REPO_ROOT/scripts/check-suites.sh"
# shellcheck source=scripts/check-select.sh
source "$REPO_ROOT/scripts/check-select.sh"
# shellcheck source=scripts/check-cache.sh
source "$REPO_ROOT/scripts/check-cache.sh"
[ "$NO_CACHE" -eq 0 ] || USE_CACHE=0
apply_gate_jobs
trap on_gate_signal INT TERM HUP

# --- Execution --------------------------------------------------------------

GATE_START_S="$SECONDS"
printf 'NV Unified Verification Runner\n'
printf '  Repo root  : %s\n' "$REPO_ROOT"
printf '  Build root : %s\n' "$BUILD_ROOT"
printf '  OS         : %s\n' "$OS_NAME"
printf '  Load       : %s\n' "$(uptime | sed -E 's/.*load averages?: *//')"
printf '  Jobs       : %s (cargo / CMake / nextest; idle CPUs by load average)\n' "$CARGO_BUILD_JOBS"
cache_init
printf '  Stage cache: %s\n' "$([ "$USE_CACHE" -eq 1 ] && printf 'on (tree %s; --no-cache to force)' "${TREE_SNAPSHOT:0:12}" || printf 'off')"
printf '  Quick mode : %s\n' "$([ "$QUICK_MODE" -eq 1 ] && printf 'yes (--quick, diff vs %s%s)' "$DIFF_BASE" "${WITH_SUITES:+, --with $WITH_SUITES}" || printf 'no (full gate)')"
validate_with_suites "$WITH_SUITES"
if [ "$QUICK_MODE" -eq 1 ]; then
  changed_files >/dev/null  # load once in this shell; suite selection reads the cache
fi

# 0. ABI codegen generate + parity check first: the background lane (ast-grep scans the tree), the
# host runtimes and every native host build read the generated (gitignored) host ABI / table /
# XXH64 vector files.
if command -v cargo >/dev/null 2>&1; then
  run_suite "ABI codegen parity" suite_abi_codegen_parity "codegen abi + --check (29 host files)"
  run_suite "ABI release clamp" suite_rust_abi_release "nativeview-abi --release id::tests"
  if rustup target list --installed 2>/dev/null | grep -qx "i686-linux-android" \
    && rustup target list --installed 2>/dev/null | grep -qx "armv7-linux-androideabi"; then
    run_suite "ABI 32-bit targets" suite_rust_abi_32bit "i686-linux-android + armv7-linux-androideabi"
  elif [ -n "${CI:-}" ] || [ "${NV_REQUIRE_32BIT_TARGETS:-0}" = "1" ]; then
    run_suite "ABI 32-bit targets" suite_rust_abi_32bit "required in CI / NV_REQUIRE_32BIT_TARGETS=1"
  else
    skip_suite "ABI 32-bit targets" "i686-linux-android or armv7-linux-androideabi target not installed"
  fi
else
  skip_suite "ABI codegen parity" "cargo not found"
  skip_suite "ABI release clamp" "cargo not found"
  skip_suite "ABI 32-bit targets" "cargo not found"
fi

# Background lane: suites that never run cargo builds, concurrent with the cargo lane below.
if command -v ast-grep >/dev/null 2>&1; then
  run_suite_bg "ast-grep lints" suite_ast_grep "ast-grep test; ast-grep scan"
else
  skip_suite "ast-grep lints" "ast-grep not found"
fi
if command -v cargo-deny >/dev/null 2>&1; then
  run_suite_bg "cargo-deny audit" suite_cargo_deny "cargo deny check"
else
  skip_suite "cargo-deny audit" "cargo-deny not found"
fi
if command -v python3 >/dev/null 2>&1 && [ -d "$REPO_ROOT/scripts/tests" ]; then
  run_suite_bg "Python script tests" suite_python_tests "unittest scripts/tests"
elif ! command -v python3 >/dev/null 2>&1; then
  skip_suite "Python script tests" "python3 not found"
else
  skip_suite "Python script tests" "scripts/tests directory not found"
fi

# 0a. Mechanical architectural invariants
if command -v cargo >/dev/null 2>&1; then
  run_suite "Arch invariants" suite_arch_invariants "cargo test --locked -p nativeview-arch-invariants"
else
  skip_suite "Arch invariants" "cargo not found"
fi
if quick_skip scaffold "Module scaffold roundtrip"; then :
elif command -v cargo >/dev/null 2>&1; then
  run_suite "Module scaffold roundtrip" suite_module_scaffold_roundtrip "[INV:module-scaffold-roundtrip] ignored build/lint/test"
else
  skip_suite "Module scaffold roundtrip" "cargo not found"
fi

# 0b2. Static host runtimes (packages/core/host-*), after codegen (they test the generated files):
# --quick runs C/C++ and TS (TS in the background lane) plus diff-selected Swift / Java / Dart.
# shellcheck source=scripts/host-runtimes.sh
source "$REPO_ROOT/scripts/host-runtimes.sh"
for host_rt in ts cxx swift java dart; do
  case "$host_rt" in
    cxx|ts) ;;
    *) if quick_skip "host-$host_rt" "Host runtime $host_rt"; then continue; fi ;;
  esac
  if host_runtime_has_tools "$host_rt"; then
    if [ "$host_rt" = ts ]; then
      run_suite_bg "Host runtime ts" suite_host_ts "packages/core/host-ts"
    else
      run_suite "Host runtime $host_rt" "suite_host_$host_rt" "packages/core/host-$host_rt"
    fi
  else
    host_rt_missing="$(host_runtime_missing_tool "$host_rt")"
    if [ "${NV_HOST_RUNTIMES_OPTIONAL:-0}" = "1" ]; then
      skip_suite "Host runtime $host_rt" "$host_rt_missing not found (NV_HOST_RUNTIMES_OPTIONAL=1)"
    else
      banner "Host runtime $host_rt [MISSING TOOLCHAIN]"
      printf 'error: %s not found; install it or set NV_HOST_RUNTIMES_OPTIONAL=1\n' "$host_rt_missing" >&2
      record_result "Host runtime $host_rt" "FAIL" "-" "$host_rt_missing not found"
    fi
  fi
done

# 0d. Rust Clippy workspace lints (native; the wasm32 lints run in "Rust WASM check")
if command -v cargo >/dev/null 2>&1; then
  run_suite "Rust Clippy" suite_rust_clippy "--workspace --all-targets (+ spatial-focus)"
else
  skip_suite "Rust Clippy" "cargo not found"
fi

# 1. Rust workspace
if command -v cargo >/dev/null 2>&1; then
  run_suite "Rust workspace" suite_rust_workspace "test --workspace + feature variants"
else
  skip_suite "Rust workspace" "cargo not found"
fi
if quick_skip bench "Rust benchmarks"; then :
elif command -v cargo >/dev/null 2>&1; then
  run_suite "Rust benchmarks" suite_rust_benches "cargo bench --workspace (Criterion)"
else
  skip_suite "Rust benchmarks" "cargo not found"
fi

# 1a. Skia desktop shell
if quick_skip skia "Skia desktop shell"; then :
elif command -v cargo >/dev/null 2>&1; then
  run_suite "Skia desktop shell" suite_skia_desktop_shell "nativeview-skia-shell --help"
else
  skip_suite "Skia desktop shell" "cargo not found"
fi

# 1a2. Skia platform GPU feature check
SKIA_GPU_FEATURE=""
case "$OS_NAME" in
  Darwin) SKIA_GPU_FEATURE="skia-metal" ;;
  Linux) SKIA_GPU_FEATURE="skia-vulkan" ;;
  MINGW*|MSYS*|CYGWIN*) SKIA_GPU_FEATURE="skia-d3d" ;;
esac
if quick_skip skia "Skia GPU feature check"; then :
elif [ -n "$SKIA_GPU_FEATURE" ] && command -v cargo >/dev/null 2>&1; then
  run_suite "Skia GPU feature check" suite_skia_gpu_check "clippy skia + $SKIA_GPU_FEATURE"
elif [ -z "$SKIA_GPU_FEATURE" ]; then
  skip_suite "Skia GPU feature check" "no platform GPU feature mapped for $OS_NAME"
else
  skip_suite "Skia GPU feature check" "cargo not found"
fi

# 1b2. Rust RPC/Hyper feature matrix & rustdoc check (native, independent of WASM target)
if quick_skip rpc "Rust RPC/Hyper feature matrix & docs"; then :
elif command -v cargo >/dev/null 2>&1; then
  run_suite "Rust RPC/Hyper feature matrix & docs" suite_rust_rpc_hyper_matrix "nativeview-http-hyper + nativeview-backend-web feature matrices + rustdoc -D warnings"
else
  skip_suite "Rust RPC/Hyper feature matrix & docs" "cargo not found"
fi

# 1c. Rust WASM check
if quick_skip wasm "Rust WASM check"; then :
elif command -v cargo >/dev/null 2>&1 && has_wasm_target; then
  run_suite "Rust WASM check" suite_rust_wasm "wasm32-unknown-unknown clippy + check (web-shell + docs-site + hash/rpc/server/issues-api)"
else
  skip_suite "Rust WASM check" "wasm32-unknown-unknown target not installed"
fi

# 1c2. Rust WASI P2 check
if quick_skip wasip2 "Rust WASI P2 check"; then :
elif command -v cargo >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -q '^wasm32-wasip2$'; then
  run_suite "Rust WASI P2 check" suite_rust_wasip2 "wasm32-wasip2 (nativeview-http-wasip2 + component fixture + wasm-tools)"
else
  skip_suite "Rust WASI P2 check" "wasm32-wasip2 target not installed"
fi

# 1d. Web WASM E2E (headless Chrome CDP)
DETECTED_CHROME_BIN=""
WEB_E2E_BUILD_BUNDLE=0
# The E2E loads every build.sh bundle (pkg/studio, pkg/counter, pkg/dev); dev is built last.
WEB_PKG_MANIFEST="$REPO_ROOT/hosts/web-shell/pkg/dev/manifest.json"
if quick_skip web-e2e "Web WASM E2E (CDP)"; then :
elif ! command -v node >/dev/null 2>&1; then
  skip_suite "Web WASM E2E (CDP)" "node not found"
elif ! has_node_websocket; then
  skip_suite "Web WASM E2E (CDP)" "Node 22+ (global WebSocket) required"
elif ! DETECTED_CHROME_BIN="$(detect_chrome_bin)"; then
  skip_suite "Web WASM E2E (CDP)" "Chrome/Chromium binary not found"
elif command -v cargo >/dev/null 2>&1 && has_wasm_target && has_wasm_bindgen; then
  WEB_E2E_BUILD_BUNDLE=1
  run_suite "Web WASM E2E (CDP)" suite_web_wasm_e2e "build.sh --dev + headless Chrome CDP"
elif [ -f "$WEB_PKG_MANIFEST" ]; then
  run_suite "Web WASM E2E (CDP, existing pkg/)" suite_web_wasm_e2e "prebuilt hosts/web-shell/pkg/ + headless Chrome CDP"
else
  skip_suite "Web WASM E2E (CDP)" "wasm-bindgen or wasm32-unknown-unknown target not installed"
fi

# Native hosts: every one is on `host-cxx` / `packages/core/host-*` + `libnv_runtime`.
# Windows: the retained model / controller / window-manager suite runs everywhere; on Windows
# (MINGW / MSYS / Git Bash) it adds the Direct2D, DirectWrite, WIC and live-window suite.
if quick_skip windows "Windows host"; then :
elif has_cmake; then
  run_suite "Windows host" suite_windows_host "CTest (+ Direct2D / window suite on Windows) + kitchen sink"
else
  skip_suite "Windows host" "cmake not found"
fi
case "$OS_NAME" in
  MINGW*|MSYS*|CYGWIN*) ;;  # the native Windows host suite above builds it
  *)
    if quick_skip windows "Windows host (MinGW cross)"; then :
    elif has_cmake && command -v ninja >/dev/null 2>&1 && has_mingw_cross; then
      run_suite "Windows host (MinGW cross)" suite_windows_mingw_cross "GCC -Werror cross-build of every target"
    else
      skip_suite "Windows host (MinGW cross)" "needs cmake, ninja, x86_64-w64-mingw32-g++ and rustup target x86_64-pc-windows-gnu"
    fi
    ;;
esac
if quick_skip qt "Qt 6 host"; then :
elif has_cmake && has_qt6; then
  run_suite "Qt 6 host" suite_qt6_host "offscreen CTest (Widgets + Quick) + kitchen sink"
elif ! has_cmake; then
  skip_suite "Qt 6 host" "cmake not found"
else
  skip_suite "Qt 6 host" "Qt6 / qmake6 not found"
fi
if quick_skip gtk "GTK4 host"; then :
elif has_cmake && command -v pkg-config >/dev/null 2>&1 && pkg-config --exists gtk4; then
  run_suite "GTK4 host" suite_gtk4_host "CTest + kitchen sink"
elif ! has_cmake; then
  skip_suite "GTK4 host" "cmake not found"
else
  skip_suite "GTK4 host" "gtk4 not found via pkg-config"
fi

if quick_skip native-modules "Native modules C++"; then :
elif has_cmake; then
  run_suite "Native modules C++" suite_native_modules "assets/camera/charts/image/media-fit CTest (ASan + UBSan)"
else
  skip_suite "Native modules C++" "cmake not found"
fi
if quick_skip os-modules "OS modules C API"; then :
elif has_cmake; then
  run_suite "OS modules C API" suite_os_modules "libnv_os_modules + C API CTest"
else
  skip_suite "OS modules C API" "cmake not found"
fi

# 3a. macOS AppKit host
if quick_skip macos "macOS AppKit host"; then :
elif [ "$OS_NAME" = "Darwin" ] && has_cmake; then
  run_suite "macOS AppKit host" suite_macos_appkit "CTest + counter & studio dylibs"
elif [ "$OS_NAME" != "Darwin" ]; then
  skip_suite "macOS AppKit host" "requires macOS (Darwin)"
else
  skip_suite "macOS AppKit host" "cmake not found"
fi

# 3b. iOS Simulator SDK ObjC++ build & verification
if quick_skip ios "iOS Simulator SDK"; then :
elif [ "$OS_NAME" = "Darwin" ] && has_cmake && command -v xcrun >/dev/null 2>&1 \
  && xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1; then
  run_suite "iOS Simulator SDK" suite_ios_simulator_sdk "ObjC++ -Wall -Wextra -Werror"
elif [ "$OS_NAME" != "Darwin" ]; then
  skip_suite "iOS Simulator SDK" "requires macOS (Darwin)"
elif ! has_cmake; then
  skip_suite "iOS Simulator SDK" "cmake not found"
else
  skip_suite "iOS Simulator SDK" "iphonesimulator SDK not installed"
fi

# 6. Android JNI host
DETECTED_JAVA_HOME=""
if quick_skip android-jni "Android JNI host"; then :
elif has_cmake && DETECTED_JAVA_HOME="$(detect_java_home)"; then
  run_suite "Android JNI host" suite_android_jni_host "android_{scene,events,pair}_jni_test (desktop JVM + libnv_runtime)"
elif ! has_cmake; then
  skip_suite "Android JNI host" "cmake not found"
else
  skip_suite "Android JNI host" "JDK / JNI headers not found"
fi

# 6b. Android & Compose backends + standard-android pack (Gradle unit tests)
DETECTED_ANDROID_SDK=""
DETECTED_HOTSPOT_JAVA_HOME=""
if quick_skip android "Android Compose kit"; then :
elif [ ! -x "$REPO_ROOT/packages/backends/compose/run-tests.sh" ]; then
  skip_suite "Android Compose kit" "packages/backends/compose/run-tests.sh not found"
elif ! DETECTED_ANDROID_SDK="$(detect_android_sdk)"; then
  skip_suite "Android Compose kit" "Android SDK not found"
elif ! DETECTED_HOTSPOT_JAVA_HOME="$(detect_hotspot_java_home)"; then
  skip_suite "Android Compose kit" "HotSpot/JBR JDK not found (OpenJ9 unsupported)"
else
  run_suite "Android Compose kit" suite_android_compose_kit "Gradle testDebugUnitTest"
fi

# 7. SwiftUI host kit
if quick_skip swiftui "SwiftUI host kit"; then :
elif command -v swift >/dev/null 2>&1; then
  run_suite "SwiftUI host kit" suite_swiftui_kit "swift test"
else
  skip_suite "SwiftUI host kit" "swift not found"
fi

# 8. Flutter host plugin
if quick_skip flutter "Flutter host plugin"; then :
elif command -v flutter >/dev/null 2>&1; then
  run_suite "Flutter host plugin" suite_flutter_plugin "flutter analyze + test"
else
  skip_suite "Flutter host plugin" "flutter not found"
fi

join_bg_suites

# --- Summary table ----------------------------------------------------------

printf '\n========================================================================\n'
printf '  VERIFICATION SUMMARY\n'
printf '========================================================================\n'
printf '%-24s  %-8s  %-7s  %s\n' "SUITE" "STATUS" "TIME" "DETAILS"
printf '%-24s  %-8s  %-7s  %s\n' "------------------------" "--------" "-------" "------------------------------"

idx=0
total="${#SUITE_NAMES[@]}"
while [ "$idx" -lt "$total" ]; do
  printf '%-24s  %-8s  %-7s  %s\n' \
    "${SUITE_NAMES[$idx]}" \
    "${SUITE_STATUSES[$idx]}" \
    "${SUITE_DURATIONS[$idx]}" \
    "${SUITE_NOTES[$idx]}"
  idx=$((idx + 1))
done

cache_commit
printf '%s\n' '------------------------------------------------------------------------'
printf 'Totals: %d PASS, %d SKIP, %d FAIL in %ds wall (load average now: %s)\n' "$PASS_COUNT" "$SKIP_COUNT" "$FAIL_COUNT" "$((SECONDS - GATE_START_S))" "$(uptime | sed -E 's/.*load averages?: *//')"
printf '%s\n' '========================================================================'

if [ "$FAIL_COUNT" -gt 0 ]; then
  exit 1
fi
