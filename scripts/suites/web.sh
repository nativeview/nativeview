# shellcheck shell=bash
# Web, WASM, and WASI P2 suite definitions for `scripts/check-all.sh`.

check_web_shell_wasm_matrix() {
  cd "$REPO_ROOT"
  attempt cargo check --locked -p nativeview-web-shell --target wasm32-unknown-unknown
  # Test targets too: `wasm_dom` checks the wasm_bindgen entrypoints on wasm32.
  attempt cargo check --locked -p nativeview-web-shell -p nativeview-backend-web --tests --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-web-shell --no-default-features --features app-studio --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-web-shell --no-default-features --features app-kitchen-sink --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-web-shell --no-default-features --features app-issues --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-backend-web-runtime --no-default-features --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-backend-web-runtime --features dev --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-backend-web-runtime --features multi-window --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-backend-web-runtime --all-features --target wasm32-unknown-unknown
}

suite_rust_wasm() {
  cd "$REPO_ROOT"
  attempt cargo clippy --locked -p nativeview-web-shell -p nativeview-docs-site --target wasm32-unknown-unknown -- -D warnings
  local features
  for features in --no-default-features "--features dev" "--features multi-window" --all-features; do
    # shellcheck disable=SC2086 # `features` is one or two words on purpose.
    attempt cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-backend-web-runtime $features --lib -- -D warnings
  done
  attempt cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-example-issues-client --features browser --lib -- -D warnings
  attempt cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-example-kitchen-sink-app --features tv-web --lib -- -D warnings
  check_web_shell_wasm_matrix
  attempt cargo check --locked -p nativeview-docs-site --target wasm32-unknown-unknown
  attempt cargo check --locked -p nativeview-hash -p nativeview-rpc -p nativeview-server -p nativeview-query -p nativeview-http-web -p nativeview-query-view -p nativeview-example-issues-api -p nativeview-example-issues-client --target wasm32-unknown-unknown
}

suite_rust_wasip2() {
  cd "$REPO_ROOT"
  attempt cargo check --locked -p nativeview-hash -p nativeview-rpc -p nativeview-server -p nativeview-query -p nativeview-http-wasip2 -p nativeview-example-issues-api --target wasm32-wasip2
  attempt cargo clippy --locked -p nativeview-http-wasip2 -p nativeview-example-issues-wasip2 --target wasm32-wasip2 -- -D warnings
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

  if command -v wasmtime >/dev/null 2>&1; then
    repo_tool wasip2-e2e "$wasm_component"
  else
    printf '[SKIP] wasmtime CLI not installed — skipped live wasmtime serve E2E\n'
  fi
}

# Public docs: content rules and compiled snippets, then the static site in headless Chrome.
suite_docs_site() {
  cd "$REPO_ROOT"
  local out="$BUILD_ROOT/docs-site"
  attempt cargo run --locked -p nativeview-cli -- docs check
  rm -rf "$out"
  # The site embeds the example apps `web-e2e` also builds.
  "$REPO_ROOT/hosts/web-shell/build.sh" --dev
  cargo run --locked -p nativeview-cli -- docs build --content docs/content --out "$out" --base-path "" \
    --site-url https://nativeview.org --web-shell-dist hosts/web-shell
  NV_CHROME_BIN="$DETECTED_CHROME_BIN" attempt node "$REPO_ROOT/examples/nativeview-docs-site/e2e/run.mjs" "$out" --shots-dir "$BUILD_ROOT/docs-site-shots"
}

suite_web_wasm_e2e() {
  cd "$REPO_ROOT"
  if [ "$WEB_E2E_BUILD_BUNDLE" -eq 1 ]; then
    "$REPO_ROOT/hosts/web-shell/build.sh" --dev
    # Live DOM sync edge cases + every bench scenario checked against the SSR rendering.
    NV_CHROME_BIN="$DETECTED_CHROME_BIN" attempt node "$REPO_ROOT/packages/tools/web-dom-bench/run.mjs" --check
    # A real app on the JavaScript engine, in Chrome without WebAssembly.
    NV_CHROME_BIN="$DETECTED_CHROME_BIN" attempt cargo test --locked -p nativeview-web-pack --test js_engine_app -- --ignored --nocapture
  fi
  NV_CHROME_BIN="$DETECTED_CHROME_BIN" \
    attempt node "$REPO_ROOT/hosts/web-shell/e2e/run.mjs" --no-screenshot
}
