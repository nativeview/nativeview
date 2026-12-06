# shellcheck shell=bash
# Toolchain detection helpers and `suite_*` definitions for `scripts/check-all.sh` (sourced; it
# owns `REPO_ROOT`, `BUILD_ROOT`, `OS_NAME`, `CMAKE_GEN_ARGS`, `CARGO_TARGET_ROOT`, the dylib paths,
# and `run_suite`).

# shellcheck source=scripts/cmake-configure.sh
source "$REPO_ROOT/scripts/cmake-configure.sh"

has_cmake() {
  command -v cmake >/dev/null 2>&1
}

has_wasm_target() {
  command -v rustup >/dev/null 2>&1 \
    && rustup target list --installed | grep -qx 'wasm32-unknown-unknown'
}

# MinGW-w64 GCC + the `x86_64-pc-windows-gnu` Rust target: cross-builds the Windows host off Windows.
has_mingw_cross() {
  command -v x86_64-w64-mingw32-g++ >/dev/null 2>&1 \
    && command -v rustup >/dev/null 2>&1 \
    && rustup target list --installed | grep -qx 'x86_64-pc-windows-gnu'
}

has_wasm_bindgen() {
  command -v "${WASM_BINDGEN:-wasm-bindgen}" >/dev/null 2>&1
}

has_node_websocket() {
  command -v node >/dev/null 2>&1 \
    && node -e 'process.exit(typeof WebSocket === "function" ? 0 : 1)' >/dev/null 2>&1
}

native_host_path() {
  local p="$1"
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*)
      if command -v cygpath >/dev/null 2>&1; then
        cygpath -w "$p"
        return 0
      fi
      ;;
  esac
  printf '%s\n' "$p"
}

detect_chrome_bin() {
  local candidate
  for candidate in \
    "${NV_CHROME_BIN:-}" \
    "${CHROME_BIN:-}" \
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
    "/Applications/Chromium.app/Contents/MacOS/Chromium" \
    "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary" \
    "/usr/bin/google-chrome" \
    "/usr/bin/google-chrome-stable" \
    "/usr/bin/chromium" \
    "/usr/bin/chromium-browser"; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  local cmd
  for cmd in google-chrome google-chrome-stable chromium chromium-browser; do
    if command -v "$cmd" >/dev/null 2>&1; then
      command -v "$cmd"
      return 0
    fi
  done
  return 1
}

has_qt6() {
  if command -v qmake6 >/dev/null 2>&1; then
    return 0
  fi
  if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists Qt6Widgets 2>/dev/null; then
    return 0
  fi
  if [ -n "${Qt6_DIR:-}" ] && [ -f "${Qt6_DIR}/Qt6Config.cmake" ]; then
    return 0
  fi
  local candidate
  for candidate in \
    /opt/homebrew/opt/qt/lib/cmake/Qt6/Qt6Config.cmake \
    /opt/homebrew/opt/qtbase/lib/cmake/Qt6/Qt6Config.cmake \
    /usr/local/opt/qt/lib/cmake/Qt6/Qt6Config.cmake \
    /usr/local/opt/qtbase/lib/cmake/Qt6/Qt6Config.cmake \
    /usr/lib/x86_64-linux-gnu/cmake/Qt6/Qt6Config.cmake \
    /usr/lib/aarch64-linux-gnu/cmake/Qt6/Qt6Config.cmake \
    /usr/lib64/cmake/Qt6/Qt6Config.cmake; do
    if [ -f "$candidate" ]; then
      return 0
    fi
  done
  return 1
}

is_openj9_java() {
  local java_bin="$1"
  "$java_bin" -version 2>&1 | grep -qi "OpenJ9"
}

detect_hotspot_java_home() {
  if [ -n "${JAVA_HOME:-}" ] && [ -x "${JAVA_HOME}/bin/java" ] && ! is_openj9_java "${JAVA_HOME}/bin/java"; then
    printf '%s\n' "$JAVA_HOME"
    return 0
  fi
  local candidate
  for candidate in \
    "/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
    "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home" \
    "/Library/Java/JavaVirtualMachines/temurin-17.jdk/Contents/Home" \
    "/usr/lib/jvm/temurin-21-jdk-amd64" \
    "/usr/lib/jvm/temurin-21-jdk-arm64" \
    "/usr/lib/jvm/java-21-openjdk-amd64" \
    "/usr/lib/jvm/java-21-openjdk-arm64" \
    "/usr/lib/jvm/java-17-openjdk-amd64" \
    "/usr/lib/jvm/java-17-openjdk-arm64" \
    "/usr/lib/jvm/default-java"; do
    if [ -x "$candidate/bin/java" ] && ! is_openj9_java "$candidate/bin/java"; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  if [ "$OS_NAME" = "Darwin" ] && [ -x /usr/libexec/java_home ]; then
    local mac_java=""
    mac_java="$(/usr/libexec/java_home 2>/dev/null || true)"
    if [ -n "$mac_java" ] && [ -x "$mac_java/bin/java" ] && ! is_openj9_java "$mac_java/bin/java"; then
      printf '%s\n' "$mac_java"
      return 0
    fi
  fi
  if command -v java >/dev/null 2>&1; then
    local java_path=""
    java_path="$(command -v java)"
    local resolved=""
    if command -v python3 >/dev/null 2>&1; then
      resolved="$(python3 -c 'import os,sys; print(os.path.dirname(os.path.dirname(os.path.realpath(sys.argv[1]))))' "$java_path" 2>/dev/null || true)"
    elif command -v readlink >/dev/null 2>&1; then
      resolved="$(dirname "$(dirname "$(readlink -f "$java_path" 2>/dev/null || printf '%s' "$java_path")")")"
    fi
    if [ -n "$resolved" ] && [ -x "$resolved/bin/java" ] && ! is_openj9_java "$resolved/bin/java"; then
      printf '%s\n' "$resolved"
      return 0
    fi
  fi
  return 1
}

detect_android_sdk() {
  local candidate
  for candidate in \
    "${ANDROID_HOME:-}" \
    "${ANDROID_SDK_ROOT:-}" \
    "$HOME/Library/Android/sdk" \
    "$HOME/Android/Sdk" \
    "/usr/local/lib/android/sdk"; do
    if [ -n "$candidate" ] && [ -d "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

detect_java_home() {
  if [ -n "${JAVA_HOME:-}" ] && [ -f "${JAVA_HOME}/include/jni.h" ]; then
    printf '%s\n' "$JAVA_HOME"
    return 0
  fi
  if [ "$OS_NAME" = "Darwin" ] && [ -x /usr/libexec/java_home ]; then
    local mac_java=""
    mac_java="$(/usr/libexec/java_home 2>/dev/null || true)"
    if [ -n "$mac_java" ] && [ -f "$mac_java/include/jni.h" ]; then
      printf '%s\n' "$mac_java"
      return 0
    fi
  fi
  if command -v javac >/dev/null 2>&1; then
    local javac_path=""
    javac_path="$(command -v javac)"
    local resolved=""
    if command -v python3 >/dev/null 2>&1; then
      resolved="$(python3 -c 'import os,sys; print(os.path.dirname(os.path.dirname(os.path.realpath(sys.argv[1]))))' "$javac_path" 2>/dev/null || true)"
    elif command -v readlink >/dev/null 2>&1; then
      resolved="$(dirname "$(dirname "$(readlink -f "$javac_path" 2>/dev/null || printf '%s' "$javac_path")")")"
    fi
    if [ -n "$resolved" ] && [ -f "$resolved/include/jni.h" ]; then
      printf '%s\n' "$resolved"
      return 0
    fi
  fi
  if [ -f /usr/lib/jvm/default-java/include/jni.h ]; then
    printf '%s\n' "/usr/lib/jvm/default-java"
    return 0
  fi
  return 1
}

# --- Suite definitions ------------------------------------------------------

# Every arch-invariants test target except `module_scaffold_roundtrip` (it runs in "Module scaffold
# roundtrip"; Clippy `--all-targets` still lints it), in one cargo invocation: the targets come from
# `cargo metadata` (no build), so a new `tests/*.rs` joins automatically. The crate has no doctests
# (`--lib --bins --test …` would skip them).
suite_arch_invariants() {
  cd "$REPO_ROOT"
  local -a targets=()
  local name
  while IFS= read -r name; do
    targets+=(--test "$name")
  done < <(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "nativeview-arch-invariants":
        for t in p["targets"]:
            if "test" in t["kind"] and t["name"] != "module_scaffold_roundtrip":
                print(t["name"])')
  if [ "${#targets[@]}" -eq 0 ]; then
    echo "error: found no nativeview-arch-invariants test targets in cargo metadata" >&2
    return 1
  fi
  cargo test --locked -p nativeview-arch-invariants --lib --bins "${targets[@]}"
}

# [INV:module-scaffold-roundtrip]: the scaffold output laid over the tree passes every repository
# guard (~1.5 min: one full guard run per shape), and builds, lints and tests (`#[ignore]`d, ~1.5 min).
suite_module_scaffold_roundtrip() {
  cd "$REPO_ROOT"
  cargo test --locked -p nativeview-arch-invariants --test module_scaffold_roundtrip -- --include-ignored
}

# Both halves always run: a failing rule self-test must not hide scan findings.
suite_ast_grep() {
  cd "$REPO_ROOT"
  local status=0
  ast-grep test || status=1
  ast-grep scan || status=1
  return "$status"
}

suite_cargo_deny() {
  cd "$REPO_ROOT"
  cargo deny check
}

suite_rust_clippy() {
  cd "$REPO_ROOT"
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo clippy --locked -p nativeview-ui --features spatial-focus --all-targets -- -D warnings
}

# The `nv_get_interface` cdylibs the native hosts load (live tests, Tier-2 hot swap). Each consumer
# builds them itself (a no-op when fresh): an earlier stage may have been a stage-cache hit.
build_host_cdylibs() {
  (cd "$REPO_ROOT" && cargo build --locked -p nativeview-example-kitchen-sink -p nativeview-studio-workspace)
}

suite_rust_workspace() {
  cd "$REPO_ROOT"
  build_host_cdylibs  # the cdylib leaves have `test = false`: only a build links them
  if [ "$QUICK_MODE" -eq 1 ] && command -v cargo-nextest >/dev/null 2>&1; then
    quick_workspace_tests
  else
    cargo test --locked --workspace --exclude nativeview-arch-invariants
  fi
  cargo test --locked -p nativeview-backend-web-runtime --all-features
  cargo test --locked -p nativeview-ui --features spatial-focus --test spatial_focus_tests
}

# --quick: the packages changed since this stage last passed (else since the merge-base with
# `DIFF_BASE`) and their reverse dependencies (scripts/check_affected.py), through nextest, which
# runs test binaries in parallel; the build stays workspace-wide, so no feature set differs from
# Clippy's or the full gate's. Doctests (nextest skips them) of the same packages through rustdoc.
quick_workspace_tests() {
  local base tree affected
  tree="${TREE_SNAPSHOT:-$(worktree_tree)}"
  base="$(stage_last_green_tree "Rust workspace" || git -C "$REPO_ROOT" merge-base "$DIFF_BASE" HEAD 2>/dev/null || true)"
  if [ -n "$base" ] && [ -n "$tree" ]; then
    affected="$(NV_SNAPSHOT_OBJECTS="$SNAPSHOT_OBJECTS" python3 "$REPO_ROOT/scripts/check_affected.py" "$REPO_ROOT" "$base" "$tree")"
  else
    affected=ALL
  fi
  if [ "$affected" = ALL ]; then
    echo "[quick] workspace tests: all packages"
    cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast
    cargo test --locked --workspace --exclude nativeview-arch-invariants --doc
    return
  fi
  local filter="" doc_pkgs=() count=0 name doctests
  while IFS="$(printf '\t')" read -r name doctests; do
    [ -n "$name" ] && [ "$name" != nativeview-arch-invariants ] || continue
    filter="${filter:+$filter | }package(=$name)"
    count=$((count + 1))
    [ "$doctests" != 1 ] || doc_pkgs+=(-p "$name")
  done <<EOF
$affected
EOF
  if [ "$count" -eq 0 ]; then
    echo "[quick] workspace tests: no package affected since ${base:0:12}"
    return 0
  fi
  printf '[quick] workspace tests: %d affected packages since %s\n' "$count" "${base:0:12}"
  cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --no-fail-fast --no-tests=pass -E "$filter"
  # `--doc` on a package without a doctest-capable lib target is an error, not a no-op.
  [ "${#doc_pkgs[@]}" -eq 0 ] || cargo test --locked --doc "${doc_pkgs[@]}"
}

# Criterion runs (bench profile). Clippy `--all-targets` type-checks every bench in --quick.
suite_rust_benches() {
  cd "$REPO_ROOT"
  cargo bench --locked --workspace
}

suite_skia_desktop_shell() {
  cd "$REPO_ROOT"
  # Golden suites (nativeview-golden, nativeview-backend-skia, nativeview-skia-shell) run in the workspace suite's
  # `cargo test --workspace --exclude nativeview-arch-invariants`.
  cargo run -p nativeview-skia-shell -- --help >/dev/null
}

suite_skia_gpu_check() {
  cd "$REPO_ROOT"
  cargo clippy --locked -p nativeview-backend-skia --features "$SKIA_GPU_FEATURE" -- -D warnings
  cargo clippy --locked -p nativeview-backend-skia-desktop --features "$SKIA_GPU_FEATURE" -- -D warnings
  cargo clippy --locked -p nativeview-skia-shell --features "$SKIA_GPU_FEATURE" -- -D warnings
}

suite_abi_codegen_parity() {
  cd "$REPO_ROOT"
  # One cargo invocation: even a no-op one fingerprints the whole xtask graph (~20 s under load).
  cargo build --locked -p nativeview-xtask
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen abi
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen abi --check
}

suite_rust_abi_release() {
  cd "$REPO_ROOT"
  cargo test --locked --release -p nativeview-abi --lib id::tests
}

suite_rust_abi_32bit() {
  cd "$REPO_ROOT"
  cargo check --locked -p nativeview-abi --target i686-linux-android
  cargo check --locked -p nativeview-abi --target armv7-linux-androideabi
}

suite_rust_rpc_hyper_matrix() {
  cd "$REPO_ROOT"
  cargo check --locked -p nativeview-http-hyper --no-default-features --all-targets
  cargo check --locked -p nativeview-http-hyper --no-default-features --features server --all-targets
  cargo check --locked -p nativeview-http-hyper --no-default-features --features client --all-targets
  cargo test --locked -p nativeview-http-hyper --no-default-features --doc
  cargo test --locked -p nativeview-http-hyper --no-default-features --features server --doc
  cargo test --locked -p nativeview-http-hyper --no-default-features --features client --doc
  # Web backend feature-gate matrix: `ssr`-only (server) and `hydrate`-only (client) builds.
  cargo check --locked -p nativeview-backend-web --no-default-features --features ssr --all-targets
  cargo check --locked -p nativeview-backend-web --no-default-features --features hydrate --all-targets
  RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items \
    -p nativeview-hash -p nativeview-rpc -p nativeview-server -p nativeview-http-hyper -p nativeview-http-wasip2 \
    -p nativeview-query -p nativeview-http-web -p nativeview-query-view \
    -p nativeview-example-issues-api -p nativeview-example-issues-client -p nativeview-example-issues-server \
    -p nativeview-example-issues-wasip2
}

check_web_shell_wasm_matrix() {
  cd "$REPO_ROOT"
  cargo check --locked -p nativeview-web-shell --target wasm32-unknown-unknown
  # Test targets too: `wasm_dom_tests` checks the wasm_bindgen entrypoints on wasm32.
  cargo check --locked -p nativeview-web-shell -p nativeview-backend-web --tests --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-web-shell --no-default-features --features app-studio --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-web-shell --no-default-features --features app-kitchen-sink --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-web-shell --no-default-features --features app-issues --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-backend-web-runtime --no-default-features --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-backend-web-runtime --features dev --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-backend-web-runtime --features multi-window --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-backend-web-runtime --all-features --target wasm32-unknown-unknown
}

suite_rust_wasm() {
  cd "$REPO_ROOT"
  cargo clippy --locked -p nativeview-web-shell -p nativeview-docs-site --target wasm32-unknown-unknown -- -D warnings
  local features
  for features in --no-default-features "--features dev" "--features multi-window" --all-features; do
    # shellcheck disable=SC2086 # `features` is one or two words on purpose.
    cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-backend-web-runtime $features --lib -- -D warnings
  done
  cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-example-issues-client --features browser --lib -- -D warnings
  cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-example-kitchen-sink-app --features tv-web --lib -- -D warnings
  check_web_shell_wasm_matrix
  cargo check --locked -p nativeview-docs-site --target wasm32-unknown-unknown
  cargo check --locked -p nativeview-hash -p nativeview-rpc -p nativeview-server -p nativeview-query -p nativeview-http-web -p nativeview-query-view -p nativeview-example-issues-api -p nativeview-example-issues-client --target wasm32-unknown-unknown
}

suite_rust_wasip2() {
  cd "$REPO_ROOT"
  cargo check --locked -p nativeview-hash -p nativeview-rpc -p nativeview-server -p nativeview-query -p nativeview-http-wasip2 -p nativeview-example-issues-api --target wasm32-wasip2
  cargo clippy --locked -p nativeview-http-wasip2 -p nativeview-example-issues-wasip2 --target wasm32-wasip2 -- -D warnings
  cargo build --locked -p nativeview-example-issues-wasip2 --target wasm32-wasip2

  local wasm_component="$CARGO_TARGET_ROOT/wasm32-wasip2/debug/nativeview_example_issues_wasip2.wasm"
  if [ ! -f "$wasm_component" ]; then
    echo "error: expected WASI P2 component at $wasm_component" >&2
    return 1
  fi

  # Verify Component Model binary header (\0asm\x0d\0\x01\0) unconditionally.
  local header_hex=""
  header_hex="$(od -An -tx1 -N8 "$wasm_component" | tr -d ' \n')"
  if [ "$header_hex" != "0061736d0d000100" ]; then
    echo "error: expected WASI Component Model header 0061736d0d000100 at $wasm_component, got '$header_hex'" >&2
    return 1
  fi

  if command -v wasm-tools >/dev/null 2>&1; then
    wasm-tools validate --features all "$wasm_component"
    local wit_out=""
    wit_out="$(wasm-tools component wit "$wasm_component")"
    if ! printf '%s\n' "$wit_out" | grep -q 'export wasi:http/incoming-handler'; then
      echo "error: $wasm_component does not export wasi:http/incoming-handler" >&2
      printf '%s\n' "$wit_out" >&2
      return 1
    fi
  else
    printf '[SKIP] wasm-tools not installed — verified Component Model binary header only\n'
  fi

  if command -v wasmtime >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1; then
    python3 "$REPO_ROOT/scripts/wasip2_serve_e2e.py" "$wasm_component"
  else
    printf '[SKIP] wasmtime CLI not installed — skipped live wasmtime serve E2E\n'
  fi
}

suite_web_wasm_e2e() {
  cd "$REPO_ROOT"
  if [ "$WEB_E2E_BUILD_BUNDLE" -eq 1 ]; then
    "$REPO_ROOT/hosts/web-shell/build.sh" --dev
  fi
  NV_CHROME_BIN="$DETECTED_CHROME_BIN" \
    node "$REPO_ROOT/hosts/web-shell/e2e/run_e2e.mjs" --no-screenshot
}

suite_python_tests() {
  cd "$REPO_ROOT"
  python3 -B -m unittest discover -s scripts/tests -v
}

# Native C++ / Apple module suites under AddressSanitizer / UBSan.
native_modules() {
  echo assets/cxx
  echo camera/cxx
  echo charts/cxx
  echo image/cxx
  echo media-fit/cxx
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

# Configures and builds the CMake project `$REPO_ROOT/$1` in `$BUILD_ROOT/$2`; further args go to the
# configure step. Steps chain with `&&`: errexit is off when a caller is a condition.
cmake_build_host() {
  local src="$REPO_ROOT/$1" build_dir="$BUILD_ROOT/$2"
  shift 2
  cmake_configure "$src" "$build_dir" ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"} "$@" &&
    cmake --build "$build_dir"
}

suite_macos_appkit() {
  local build_dir="$BUILD_ROOT/macos-shell"
  cmake_build_host hosts/macos-shell macos-shell
  build_host_cdylibs
  if otool -L "$build_dir/nv_macos_shell" | grep -E 'WebKit|AVFoundation|CoreMedia'; then
    echo "error: default nv_macos_shell unexpectedly linked optional module frameworks" >&2
    return 1
  fi
  if [ ! -f "$KITCHEN_SINK_DYLIB" ]; then
    echo "error: expected kitchen-sink dylib at $KITCHEN_SINK_DYLIB" >&2
    return 1
  fi
  if [ ! -f "$STUDIO_DYLIB" ]; then
    echo "error: expected studio dylib at $STUDIO_DYLIB" >&2
    return 1
  fi
  NV_TEST_KITCHEN_SINK_DYLIB="$KITCHEN_SINK_DYLIB" \
    NV_TEST_STUDIO_DYLIB="$STUDIO_DYLIB" \
    ctest --test-dir "$build_dir" --output-on-failure || return 1
  local empty_dir="$BUILD_ROOT/macos-shell-empty"
  cmake_configure hosts/macos-shell "$empty_dir" ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"} -DNV_SKIP_CODEGEN=ON -DNV_MODULES="" || return 1
  cmake --build "$empty_dir" --target nv_macos_shell || return 1
  if nm -U "$empty_dir/nv_macos_shell" | grep -E 'NvAppleTextInput|NvInputTextField|NvSecureInputTextField|make_text_input_view_component|text_input5apple'; then
    echo "error: empty nv_macos_shell unexpectedly linked text-input module symbols" >&2
    return 1
  fi
}

has_ios_sim_target() {
  command -v rustup >/dev/null 2>&1 \
    && rustup target list --installed | grep -qx 'aarch64-apple-ios-sim'
}

# Steps chain with `&&`: errexit is off when a caller is a condition.
suite_ios_simulator_sdk() {
  cd "$REPO_ROOT" || return 1
  local sdkroot target_root rt_lib
  sdkroot="$(xcrun --sdk iphonesimulator --show-sdk-path)" || return 1
  target_root="${CARGO_TARGET_ROOT:-${CARGO_TARGET_DIR:-$REPO_ROOT/target}}"
  rt_lib="$target_root/aarch64-apple-ios-sim/debug/libnv_runtime.a"
  local rt_cmake_args=()
  local can_link=0
  if has_ios_sim_target; then
    SDKROOT="$sdkroot" IPHONEOS_DEPLOYMENT_TARGET=17.0 \
      cargo rustc --locked -p nativeview-runtime --lib --crate-type staticlib --target aarch64-apple-ios-sim || return 1
    rt_cmake_args=("-DNV_RUNTIME_PREBUILT_LIB=$rt_lib")
    can_link=1
  else
    rt_cmake_args=("-DNV_RUNTIME_SKIP_CARGO=ON")
  fi

  local base_dir="$BUILD_ROOT/ios-shell-base"
  local all_dir="$BUILD_ROOT/ios-shell-all"
  local common_cmake=(
    ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"}
    -DCMAKE_SYSTEM_NAME=iOS
    -DCMAKE_OSX_SYSROOT=iphonesimulator
    -DCMAKE_OSX_ARCHITECTURES=arm64
    -DCMAKE_OSX_DEPLOYMENT_TARGET=17.0
    -DCMAKE_BUILD_TYPE=Debug
    -DNV_SKIP_CODEGEN=ON
    -DNV_HOST_SANITIZE=OFF
    ${rt_cmake_args[@]+"${rt_cmake_args[@]}"}
  )

  # 1. Default iOS Simulator host (`-DNV_MODULES=""`): proves zero optional module coupling.
  cmake_configure hosts/ios-shell "$base_dir" "${common_cmake[@]}" -DNV_MODULES="" || return 1
  if [ "$can_link" -eq 1 ]; then
    cmake --build "$base_dir" --target nv_ios_shell --parallel || return 1
    if otool -L "$base_dir/nv_ios_shell" | grep -E 'WebKit|AVFoundation|CoreMedia|ImageIO'; then
      echo "error: default nv_ios_shell unexpectedly linked optional module frameworks" >&2
      return 1
    fi
    if nm -U "$base_dir/nv_ios_shell" | grep -E 'NvAppleTextInput|NvIosTextField|NvIosTextView|make_text_input_view_component|text_input5apple'; then
      echo "error: default nv_ios_shell unexpectedly linked text-input module symbols" >&2
      return 1
    fi
  else
    cmake --build "$base_dir" --target nv_backend_apple --parallel || return 1
  fi

  # 2. Full iOS Simulator host (`-DNV_MODULES="svg;canvas;image;text-input;toggle;gauge;progress;date-text;charts;camera;blur;video;webview"`).
  cmake_configure hosts/ios-shell "$all_dir" "${common_cmake[@]}" -DNV_MODULES="svg;canvas;image;text-input;toggle;gauge;progress;date-text;charts;camera;blur;video;webview" || return 1
  if [ "$can_link" -eq 1 ]; then
    cmake --build "$all_dir" --target nv_ios_shell --parallel || return 1
    otool -L "$all_dir/nv_ios_shell" | grep -q 'AVFoundation' || {
      echo "error: full nv_ios_shell missing AVFoundation" >&2
      return 1
    }
    otool -L "$all_dir/nv_ios_shell" | grep -q 'WebKit' || {
      echo "error: full nv_ios_shell missing WebKit" >&2
      return 1
    }
    otool -L "$all_dir/nv_ios_shell" | grep -q 'ImageIO' || {
      echo "error: full nv_ios_shell missing ImageIO" >&2
      return 1
    }
  else
    cmake --build "$all_dir" --target nv_backend_apple nv_svg_apple nv_canvas_apple nv_image_apple nv_text_input_apple nv_toggle_apple nv_gauge_apple nv_progress_apple nv_date_text_apple nv_charts_apple nv_blur_apple nv_video_view_apple nv_webview_view_apple nv_camera_apple --parallel || return 1
  fi

  # 3. visionOS Simulator syntax check on UIKit app-scene core (when xrsimulator SDK is installed).
  if xcrun --sdk xrsimulator --show-sdk-path >/dev/null 2>&1; then
    xcrun --sdk xrsimulator clang \
      -std=c11 -fobjc-arc -Wall -Wextra -Werror -fsyntax-only \
      -Ipackages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/include \
      packages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/nv_app_scene_uikit_core.m || return 1
  fi

  # 4. UIKit app-scene host unit test on macOS.
  local uikit_test_bin
  uikit_test_bin="$(mktemp -t nv_uikit_host_test_XXXXXX)"
  xcrun --sdk macosx clang++ -std=c++20 -fobjc-arc -Wall -Wextra -Werror \
    -DNV_APP_SCENE_UIKIT_HOST_TEST=1 \
    -Ipackages/core/host-cxx/include \
    -Ipackages/modules/app-scene/cxx/include \
    -Ipackages/modules/app-scene/apple \
    -Ipackages/modules/app-scene/apple/Sources/NativeViewAppSceneUiKitCore/include \
    packages/modules/app-scene/apple/NvAppSceneUiKit.mm \
    packages/modules/app-scene/apple/Tests/uikit_host_test.mm \
    -o "$uikit_test_bin" &&
  "$uikit_test_bin" &&
  rm -f "$uikit_test_bin"
}

# Configures + builds a desktop C++ host (`hosts/<name>`) and runs its CTest with the live
# kitchen-sink `cdylib` test required (built here; never skipped silently). Extra args prefix
# ctest (e.g. `xvfb-run -a`).
run_desktop_host_ctest() {
  local name="$1"
  shift
  local build_dir="$BUILD_ROOT/$name"
  cmake_build_host "hosts/$name" "$name"
  build_host_cdylibs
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

suite_android_jni_host() {
  local build_dir="$BUILD_ROOT/android-shell"
  JAVA_HOME="$DETECTED_JAVA_HOME" cmake_build_host hosts/android-shell android-shell
  JAVA_HOME="$DETECTED_JAVA_HOME" ctest --test-dir "$build_dir" --output-on-failure
}

suite_android_compose_kit() {
  local gradlew="$REPO_ROOT/packages/backends/compose/gradlew"
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$gradlew" -p "$REPO_ROOT/packages/backends/android" testDebugUnitTest --no-daemon --console=plain
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$REPO_ROOT/packages/backends/compose/run-tests.sh" testDebugUnitTest --no-daemon --console=plain
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$gradlew" -p "$REPO_ROOT/packages/modules/media-fit/android" testDebugUnitTest --no-daemon --console=plain
  for cap in image svg canvas toggle gauge progress date-text charts text-input; do
    JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
      ANDROID_HOME="$DETECTED_ANDROID_SDK" \
      "$gradlew" -p "$REPO_ROOT/packages/modules/$cap/android" testDebugUnitTest --no-daemon --console=plain
    JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
      ANDROID_HOME="$DETECTED_ANDROID_SDK" \
      "$gradlew" -p "$REPO_ROOT/packages/modules/$cap/compose" testDebugUnitTest --no-daemon --console=plain
  done
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$gradlew" -p "$REPO_ROOT/packages/packs/standard-android" testDebugUnitTest --no-daemon --console=plain
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$gradlew" -p "$REPO_ROOT/packages/modules/linking/android" testDebugUnitTest --no-daemon --console=plain
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$gradlew" -p "$REPO_ROOT/packages/modules/widgets/android" testDebugUnitTest --no-daemon --console=plain
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$REPO_ROOT/packages/modules/camera/android/run-tests.sh" testDebugUnitTest --no-daemon --console=plain
}

# The live runtime tests (`NvLiveRuntimeTests`) need libnv_runtime + the host fixture app.
suite_swiftui_kit() {
  host_runtime_ffi_libs || return 1
  swift test \
    --package-path "$REPO_ROOT/packages/backends/apple" \
    --scratch-path "$BUILD_ROOT/backend-apple" \
    -Xswiftc -warnings-as-errors
  swift test \
    --package-path "$REPO_ROOT/packages/backends/swiftui" \
    --scratch-path "$BUILD_ROOT/backend-swiftui" \
    -Xswiftc -warnings-as-errors
  for mod in media-fit svg canvas image text-input toggle gauge progress date-text charts; do
    swift test \
      --package-path "$REPO_ROOT/packages/modules/$mod" \
      --scratch-path "$BUILD_ROOT/${mod}-apple" \
      -Xswiftc -warnings-as-errors || return 1
  done
  swift test \
    --package-path "$REPO_ROOT/packages/packs/standard-swift" \
    --scratch-path "$BUILD_ROOT/pack-standard-swift" \
    -Xswiftc -warnings-as-errors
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
    for cap in blur camera canvas charts clipboard date-text filesystem gauge haptics image linking media-fit progress secure-store svg system-env text-input toggle; do
      (cd "$REPO_ROOT/packages/modules/$cap/dart" && (dart pub get --offline || dart pub get) && dart analyze --fatal-infos && dart test) || status=1
    done
  fi
  if [ "$status" -eq 0 ]; then
    local fcap
    for fcap in blur camera canvas charts date-text gauge image progress svg text-input toggle; do
      (cd "$REPO_ROOT/packages/modules/$fcap/flutter" && (flutter pub get --offline || flutter pub get) && flutter analyze --fatal-infos && flutter test) || status=1
    done
  fi
  rm -rf "$generated"
  cleanup_flutter_build_dirs
  return "$status"
}
