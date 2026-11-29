# shellcheck shell=bash
# Toolchain detection helpers and `suite_*` definitions for `scripts/check-all.sh` (sourced; it
# owns `REPO_ROOT`, `BUILD_ROOT`, `OS_NAME`, `CMAKE_GEN_ARGS`, the dylib paths, and `run_suite`).

has_cmake() {
  command -v cmake >/dev/null 2>&1
}

has_wasm_target() {
  command -v rustup >/dev/null 2>&1 \
    && rustup target list --installed | grep -qx 'wasm32-unknown-unknown'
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
    "${NVE_CHROME_BIN:-}" \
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

suite_arch_invariants() {
  cd "$REPO_ROOT"
  cargo test --locked -p nve-arch-invariants
}

suite_ast_grep() {
  cd "$REPO_ROOT"
  ast-grep test && ast-grep scan
}

suite_cargo_deny() {
  cd "$REPO_ROOT"
  cargo deny check
}

suite_rust_clippy() {
  cd "$REPO_ROOT"
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo clippy --locked -p nve-ui --features spatial-focus --all-targets -- -D warnings
  if has_wasm_target; then
    cargo clippy --locked -p nve-web-shell -p nve-docs-site --target wasm32-unknown-unknown -- -D warnings
  fi
}

suite_rust_workspace() {
  cd "$REPO_ROOT"
  cargo build -p nve-example-kitchen-sink -p nve-studio-workspace
  cargo test --workspace --exclude nve-arch-invariants
  cargo test --locked -p nve-ui --features spatial-focus --test spatial_focus_tests
  cargo bench --no-run
  if [ "$QUICK_MODE" -eq 0 ]; then
    cargo bench --workspace
  fi
}

suite_skia_desktop_shell() {
  cd "$REPO_ROOT"
  cargo test -p nve-backend-skia -p nve-skia-shell
  cargo test --locked -p nve-backend-skia --features skia --test golden_files --test golden_gpu_parity
  cargo run -p nve-skia-shell -- --help >/dev/null
}

suite_skia_gpu_check() {
  cd "$REPO_ROOT"
  cargo clippy --locked -p nve-backend-skia --features skia -- -D warnings
  cargo clippy --locked -p nve-backend-skia --features "$SKIA_GPU_FEATURE" -- -D warnings
  cargo clippy --locked -p nve-skia-shell --features "$SKIA_GPU_FEATURE" -- -D warnings
}

suite_abi_codegen_parity() {
  cd "$REPO_ROOT"
  cargo run --locked -p nve-cli -- codegen abi
  cargo run --locked -p nve-cli -- codegen abi --check
}

suite_rust_abi_release() {
  cd "$REPO_ROOT"
  cargo test --locked --release -p nve-abi --lib id::tests
}

suite_rust_abi_32bit() {
  cd "$REPO_ROOT"
  cargo check --locked -p nve-abi --target i686-linux-android
  cargo check --locked -p nve-abi --target armv7-linux-androideabi
}

suite_rust_rpc_hyper_matrix() {
  cd "$REPO_ROOT"
  cargo check --locked -p nve-http-hyper --no-default-features --all-targets
  cargo check --locked -p nve-http-hyper --no-default-features --features server --all-targets
  cargo check --locked -p nve-http-hyper --no-default-features --features client --all-targets
  cargo test --locked -p nve-http-hyper --no-default-features --doc
  cargo test --locked -p nve-http-hyper --no-default-features --features server --doc
  cargo test --locked -p nve-http-hyper --no-default-features --features client --doc
  # Web backend feature-gate matrix: `ssr`-only (server) and `hydrate`-only (client) builds.
  cargo check --locked -p nve-backend-web --no-default-features --features ssr --all-targets
  cargo check --locked -p nve-backend-web --no-default-features --features hydrate --all-targets
  RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items \
    -p nve-hash -p nve-rpc -p nve-server -p nve-http-hyper -p nve-http-wasip2 \
    -p nve-query -p nve-http-web -p nve-query-dioxus \
    -p nve-example-issues-api -p nve-example-issues-client -p nve-example-issues-server \
    -p nve-example-issues-wasip2
}

suite_rust_wasm() {
  cd "$REPO_ROOT"
  cargo check --locked -p nve-web-shell --target wasm32-unknown-unknown
  cargo check --locked -p nve-web-shell --no-default-features --features app-issues --target wasm32-unknown-unknown
  cargo check --locked -p nve-docs-site --target wasm32-unknown-unknown
  cargo check --locked -p nve-hash -p nve-rpc -p nve-server -p nve-query -p nve-http-web -p nve-query-dioxus -p nve-example-issues-api -p nve-example-issues-client --target wasm32-unknown-unknown
}

suite_rust_wasip2() {
  cd "$REPO_ROOT"
  cargo check --locked -p nve-hash -p nve-rpc -p nve-server -p nve-query -p nve-http-wasip2 -p nve-example-issues-api --target wasm32-wasip2
  cargo clippy --locked -p nve-http-wasip2 -p nve-example-issues-wasip2 --target wasm32-wasip2 -- -D warnings
  cargo build --locked -p nve-example-issues-wasip2 --target wasm32-wasip2

  local wasm_component="$REPO_ROOT/target/wasm32-wasip2/debug/nve_example_issues_wasip2.wasm"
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
    python3 - "$wasm_component" <<'PY'
import http.client
import socket
import subprocess
import sys
import time

wasm_path = sys.argv[1]
with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]

addr = f"127.0.0.1:{port}"
proc = subprocess.Popen(
    ["wasmtime", "serve", "-S", "common", "--addr", addr, wasm_path],
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
)
try:
    deadline = time.monotonic() + 10.0
    ready = False
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate(timeout=2)
            raise RuntimeError(f"wasmtime serve exited early ({proc.returncode}): {err.decode('utf-8', 'replace')}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                ready = True
                break
        except OSError:
            time.sleep(0.05)
    if not ready:
        raise RuntimeError(f"wasmtime serve failed to bind {addr} within 10s")

    # 1. Authenticated CBOR POST /rpc/issues.v1.Issues/List (empty CBOR map 0xa0) -> 200 application/cbor.
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\xa0",
        headers={
            "Content-Type": "application/cbor",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp = conn.getresponse()
    body = resp.read()
    assert resp.status == 200, f"expected 200, got {resp.status}: {body!r}"
    assert resp.getheader("content-type", "").startswith("application/cbor"), resp.getheaders()
    assert len(body) > 0, "expected non-empty CBOR issue list"

    # 2. Unauthenticated CBOR POST -> 401 protocol error.
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\xa0",
        headers={
            "Content-Type": "application/cbor",
            "Origin": "http://127.0.0.1:8080",
        },
    )
    resp2 = conn.getresponse()
    _ = resp2.read()
    assert resp2.status == 401, f"expected 401, got {resp2.status}"

    # 3. OPTIONS CORS preflight -> 204 No Content with Access-Control-Allow-Origin.
    conn.request(
        "OPTIONS",
        "/rpc/issues.v1.Issues/List",
        headers={
            "Origin": "http://127.0.0.1:8080",
            "Access-Control-Request-Method": "POST",
        },
    )
    resp3 = conn.getresponse()
    body3 = resp3.read()
    assert resp3.status == 204, f"expected 204, got {resp3.status}: {body3!r}"
    assert resp3.getheader("access-control-allow-origin") == "http://127.0.0.1:8080", resp3.getheaders()

    # 4. > 64 KiB response body via stateless FixtureBlob (CBOR u32(98304) = 0x1a00018000) -> 200.
    conn.request(
        "POST",
        "/rpc/wasi.v1.Fixture/Blob",
        body=b"\x1a\x00\x01\x80\x00",
        headers={
            "Content-Type": "application/cbor",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp4 = conn.getresponse()
    body4 = resp4.read()
    assert resp4.status == 200, f"expected 200 for 96 KiB blob, got {resp4.status}"
    assert len(body4) > 96 * 1024, f"expected > 96 KiB CBOR blob, got {len(body4)} bytes"

    # 5. Chunked request body (Transfer-Encoding: chunked) -> 200.
    conn.putrequest("POST", "/rpc/issues.v1.Issues/List")
    conn.putheader("Content-Type", "application/cbor")
    conn.putheader("Authorization", "Bearer native-demo-bearer")
    conn.putheader("Transfer-Encoding", "chunked")
    conn.endheaders()
    conn.send(b"1\r\n\xa0\r\n0\r\n\r\n")
    resp5 = conn.getresponse()
    body5 = resp5.read()
    assert resp5.status == 200, f"expected 200 for chunked body, got {resp5.status}: {body5!r}"
    assert len(body5) > 0

    # 6. Oversized body (> 1 MiB ServerConfig::max_body_bytes) -> 413 Payload Too Large + CORS.
    conn.request(
        "POST",
        "/rpc/issues.v1.Issues/List",
        body=b"\x00" * (1024 * 1024 + 64),
        headers={
            "Content-Type": "application/cbor",
            "Origin": "http://127.0.0.1:8080",
            "Authorization": "Bearer native-demo-bearer",
        },
    )
    resp6 = conn.getresponse()
    _ = resp6.read()
    assert resp6.status == 413, f"expected 413 for oversized body, got {resp6.status}"
    assert resp6.getheader("access-control-allow-origin") == "http://127.0.0.1:8080", resp6.getheaders()
    conn.close()
finally:
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
PY
  else
    printf '[SKIP] wasmtime CLI not installed — skipped live wasmtime serve E2E\n'
  fi
}

suite_web_wasm_e2e() {
  cd "$REPO_ROOT"
  if [ "$WEB_E2E_BUILD_BUNDLE" -eq 1 ]; then
    "$REPO_ROOT/hosts/web-shell/build.sh" --dev
  fi
  NVE_CHROME_BIN="$DETECTED_CHROME_BIN" \
    node "$REPO_ROOT/hosts/web-shell/e2e/run_e2e.mjs" --no-screenshot
}

suite_python_tests() {
  cd "$REPO_ROOT"
  python3 -B -m unittest discover -s scripts/tests -v
}

# Header-only native-view codecs + the camera module's C++ codec (and, on macOS, its AppKit
# adapter) under AddressSanitizer / UBSan.
suite_native_modules() {
  local san=(-DCMAKE_BUILD_TYPE=Debug)
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *)
      san+=("-DCMAKE_CXX_FLAGS=-fsanitize=address,undefined -fno-sanitize-recover=all"
        "-DCMAKE_OBJCXX_FLAGS=-fsanitize=address,undefined -fno-sanitize-recover=all"
        "-DCMAKE_EXE_LINKER_FLAGS=-fsanitize=address,undefined")
      ;;
  esac
  local mods=(native-views/cxx camera/cxx) mod dir
  [ "$OS_NAME" = "Darwin" ] && mods+=(camera/apple)
  for mod in "${mods[@]}"; do
    dir="$BUILD_ROOT/modules/$mod"
    cmake -S "$REPO_ROOT/packages/modules/$mod" -B "$dir" ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"} \
      -DNVE_HOST_CXX_BUILD_TESTS=OFF "${san[@]}"
    cmake --build "$dir"
    ctest --test-dir "$dir" --output-on-failure
  done
}

suite_macos_appkit() {
  local build_dir="$BUILD_ROOT/macos-shell"
  cmake -S "$REPO_ROOT/hosts/macos-shell" -B "$build_dir" \
    ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"}
  cmake --build "$build_dir"
  if otool -L "$build_dir/nve_macos_shell" | grep -E 'WebKit|AVFoundation|CoreMedia'; then
    echo "error: default nve_macos_shell unexpectedly linked optional module frameworks" >&2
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
  NVE_TEST_KITCHEN_SINK_DYLIB="$KITCHEN_SINK_DYLIB" \
    NVE_TEST_STUDIO_DYLIB="$STUDIO_DYLIB" \
    ctest --test-dir "$build_dir" --output-on-failure
}

suite_ios_simulator_sdk() {
  cd "$REPO_ROOT"
  # 1. Default build (zero optional module includes / defines — proves zero coupling in apple-common).
  xcrun --sdk iphonesimulator clang++ \
    -std=c++20 -fobjc-arc -Wall -Wextra -Werror -fsyntax-only \
    -Ipackages/core/host-cxx/include \
    -Ipackages/modules/canvas/cxx/include \
    -Ihosts/apple-common \
    -Ihosts/ios-shell \
    hosts/apple-common/*.mm \
    hosts/ios-shell/*.mm
  # 2. Full Direct-FFI OS modules + opt-in native views & camera build.
  xcrun --sdk iphonesimulator clang++ \
    -std=c++20 -fobjc-arc -Wall -Wextra -Werror -fsyntax-only \
    -DNVE_ENABLE_OS_MODULES=1 -DNVE_ENABLE_NATIVE_VIEWS=1 -DNVE_ENABLE_CAMERA=1 \
    -Ipackages/core/host-cxx/include \
    -Ipackages/modules/canvas/cxx/include \
    -Ipackages/modules/clipboard/cxx/include \
    -Ipackages/modules/clipboard/cxx/apple \
    -Ipackages/modules/filesystem/cxx/include \
    -Ipackages/modules/filesystem/cxx/apple \
    -Ipackages/modules/secure-store/cxx/include \
    -Ipackages/modules/secure-store/cxx/apple \
    -Ipackages/modules/linking/cxx/include \
    -Ipackages/modules/linking/cxx/apple \
    -Ipackages/modules/system-env/cxx/include \
    -Ipackages/modules/system-env/cxx/apple \
    -Ipackages/modules/haptics/cxx/include \
    -Ipackages/modules/haptics/cxx/apple \
    -Ipackages/modules/desktop-menu/cxx/include \
    -Ipackages/modules/desktop-menu/cxx/apple \
    -Ipackages/modules/blur/cxx/include \
    -Ipackages/modules/blur/apple \
    -Ipackages/modules/video/cxx/include \
    -Ipackages/modules/video/apple \
    -Ipackages/modules/webview/cxx/include \
    -Ipackages/modules/webview/apple \
    -Ipackages/modules/camera/cxx/include \
    -Ipackages/modules/camera/apple \
    -Ihosts/apple-common \
    -Ihosts/ios-shell \
    hosts/apple-common/*.mm \
    hosts/ios-shell/*.mm \
    packages/modules/clipboard/cxx/apple/*.mm \
    packages/modules/filesystem/cxx/apple/*.mm \
    packages/modules/secure-store/cxx/apple/*.mm \
    packages/modules/linking/cxx/apple/*.mm \
    packages/modules/system-env/cxx/apple/*.mm \
    packages/modules/haptics/cxx/apple/*.mm \
    packages/modules/desktop-menu/cxx/apple/*.mm \
    packages/modules/blur/apple/*.mm \
    packages/modules/video/apple/*.mm \
    packages/modules/webview/apple/*.mm \
    packages/modules/camera/apple/*.mm
}

# Configures + builds a desktop C++ host (`hosts/<name>`) and runs its CTest with the live
# kitchen-sink `cdylib` test required (built here; never skipped silently). Extra args prefix
# ctest (e.g. `xvfb-run -a`).
run_desktop_host_ctest() {
  local name="$1"
  shift
  local build_dir="$BUILD_ROOT/$name"
  cmake -S "$REPO_ROOT/hosts/$name" -B "$build_dir" \
    ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"}
  cmake --build "$build_dir"
  (cd "$REPO_ROOT" && cargo build --locked -p nve-example-kitchen-sink)
  if [ ! -f "$KITCHEN_SINK_DYLIB" ]; then
    echo "error: expected kitchen-sink dylib at $KITCHEN_SINK_DYLIB" >&2
    return 1
  fi
  NVE_TEST_KITCHEN_SINK_DYLIB="$(native_host_path "$KITCHEN_SINK_DYLIB")" \
    ${1+"$@"} ctest --test-dir "$build_dir" --output-on-failure
}

suite_windows_host() {
  run_desktop_host_ctest windows-shell
}

suite_qt6_host() {
  # `qt_shell_test` / `qt_quick_test` set their own offscreen platform.
  run_desktop_host_ctest qt-shell
}

suite_gtk4_host() {
  if [ "$OS_NAME" = "Linux" ] && [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && command -v xvfb-run >/dev/null 2>&1; then
    run_desktop_host_ctest gtk-shell xvfb-run -a
  else
    run_desktop_host_ctest gtk-shell
  fi
}

suite_android_jni_host() {
  local build_dir="$BUILD_ROOT/android-shell"
  JAVA_HOME="$DETECTED_JAVA_HOME" cmake -S "$REPO_ROOT/hosts/android-shell" -B "$build_dir" \
    ${CMAKE_GEN_ARGS[@]+"${CMAKE_GEN_ARGS[@]}"}
  cmake --build "$build_dir"
  JAVA_HOME="$DETECTED_JAVA_HOME" ctest --test-dir "$build_dir" --output-on-failure
}

suite_android_compose_kit() {
  JAVA_HOME="$DETECTED_HOTSPOT_JAVA_HOME" \
    ANDROID_HOME="$DETECTED_ANDROID_SDK" \
    "$REPO_ROOT/hosts/compose-kit/run-tests.sh" testDebugUnitTest --console=plain
}

# The live runtime tests (`NveLiveRuntimeTests`) need libnve_runtime + the host fixture app.
suite_swiftui_kit() {
  host_runtime_ffi_libs || return 1
  swift test \
    --package-path "$REPO_ROOT/hosts/swiftui-kit" \
    --scratch-path "$BUILD_ROOT/swiftui-kit" \
    -Xswiftc -warnings-as-errors
}

# Live runtime widget tests need libnve_runtime + the kitchen sink; the export fixture's generated
# widget (gitignored `test/generated/`) is analyzed against the plugin API, then removed.
suite_flutter_plugin() {
  local generated="$REPO_ROOT/hosts/flutter-plugin/test/generated"
  host_runtime_ffi_libs || return 1
  rm -rf "$BUILD_ROOT/flutter-export" "$generated"
  cargo run --locked -q -p nve-cli -- codegen export "$REPO_ROOT/hosts/flutter-plugin/test/fixtures/export_spec.json" \
    --target flutter --out "$BUILD_ROOT/flutter-export" || return 1
  mkdir -p "$generated"
  cp "$BUILD_ROOT"/flutter-export/flutter/*.generated.dart "$generated/"
  local status=0
  # `&&`, not `set -e`: errexit is ignored inside a subshell that is the left side of `||`.
  (cd "$REPO_ROOT/hosts/flutter-plugin" && flutter pub get && flutter analyze --fatal-infos && flutter test) || status=1
  if [ "$status" -eq 0 ] && command -v dart >/dev/null 2>&1; then
    local cap
    for cap in clipboard filesystem haptics linking secure-store system-env; do
      (cd "$REPO_ROOT/packages/modules/$cap/dart" && (dart pub get --offline || dart pub get) && dart analyze --fatal-infos && dart test) || status=1
    done
  fi
  rm -rf "$generated"
  if [ "$FLUTTER_BUILD_EXISTED" -eq 0 ] && [ -d "$FLUTTER_BUILD_DIR" ]; then
    rm -rf "$FLUTTER_BUILD_DIR"
  fi
  return "$status"
}
