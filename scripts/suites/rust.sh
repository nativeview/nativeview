# shellcheck shell=bash
# Rust workspace, static-analysis, ABI, Skia, and RPC suite definitions for `scripts/check-all.sh`.

# Every arch-invariants test target except `module_scaffold_roundtrip` (it runs in "Module scaffold
# roundtrip"; Clippy `--all-targets` still lints it), in one cargo invocation. The targets are
# cargo's auto-discovered `tests/*.rs` and `tests/*/main.rs`, so a new one joins automatically.
# The crate has no doctests (`--lib --test …` would skip them).
suite_arch_invariants() {
  cd "$REPO_ROOT"
  local -a targets=()
  local file name
  for file in packages/tools/arch-invariants/tests/*.rs packages/tools/arch-invariants/tests/*/main.rs; do
    [ -f "$file" ] || continue
    case "$file" in */main.rs) name="$(basename "$(dirname "$file")")" ;; *) name="$(basename "$file" .rs)" ;; esac
    [ "$name" = module_scaffold_roundtrip ] || targets+=(--test "$name")
  done
  if [ "${#targets[@]}" -eq 0 ]; then
    echo "error: found no nativeview-arch-invariants test targets" >&2
    return 1
  fi
  cargo test --locked -p nativeview-arch-invariants --lib "${targets[@]}"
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

# `packages/tools/workspace-hack` matches what `cargo hakari generate` derives from the current
# dependency graph (`.config/hakari.toml`): exit 1 and a diff when a dependency or feature change
# was landed without regenerating it.
suite_hakari() {
  cd "$REPO_ROOT"
  cargo hakari generate --diff
}

suite_rust_clippy() {
  cd "$REPO_ROOT"
  local yoga_dir
  yoga_dir="$(bash "$REPO_ROOT/scripts/fetch-yoga.sh")"
  RN_REACT_COMMON_DIR="$yoga_dir" cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo clippy --locked -p nativeview-ui --features spatial-focus --all-targets -- -D warnings
}

suite_rust_workspace() {
  cd "$REPO_ROOT"
  local yoga_dir
  yoga_dir="$(bash "$REPO_ROOT/scripts/fetch-yoga.sh")"
  build_host_cdylibs  # the cdylib leaves have `test = false`: only a build links them
  RN_REACT_COMMON_DIR="$yoga_dir" NV_REQUIRE_YOGA=1 cargo nextest run --locked --workspace --exclude nativeview-arch-invariants --exclude nativeview-cli
  # The CLI needs the feature `origins`, and Cargo would turn it on for the whole workspace.
  cargo nextest run --locked -p nativeview-cli -p nativeview-app -p nativeview-style -p nativeview-view --features nativeview-app/origins
  cargo nextest run --locked -p nativeview-ui -p nativeview-backend-skia-desktop \
    --features nativeview-ui/origins,nativeview-backend-skia-desktop/origins --test component_page --test component_page_tab
  cargo test --locked --workspace --exclude nativeview-arch-invariants --doc
  cargo nextest run --locked -p nativeview-backend-web-runtime --all-features
  cargo nextest run --locked -p nativeview-ui --features spatial-focus --test spatial_focus
}

suite_module_examples() {
  cd "$REPO_ROOT"
  bash "$REPO_ROOT/scripts/check-module-examples.sh" --all
}

# Criterion runs (bench profile).
suite_rust_benches() {
  cd "$REPO_ROOT"
  cargo bench --locked --workspace
}

suite_skia_desktop_shell() {
  cd "$REPO_ROOT"
  # Golden suites (nativeview-golden, nativeview-backend-skia, nativeview-skia-shell) run in the workspace suite's
  # `cargo nextest run --workspace --exclude nativeview-arch-invariants`.
  cargo run -p nativeview-skia-shell -- --help >/dev/null
}

suite_skia_gpu_check() {
  cd "$REPO_ROOT"
  cargo clippy --locked -p nativeview-backend-skia --features "$SKIA_GPU_FEATURE" -- -D warnings
  cargo clippy --locked -p nativeview-backend-skia-desktop --features "$SKIA_GPU_FEATURE" -- -D warnings
  cargo clippy --locked -p nativeview-skia-shell --features "$SKIA_GPU_FEATURE" -- -D warnings
}

suite_tui() {
  cd "$REPO_ROOT"
  local -a tui_pkgs=(-p nativeview-backend-tui -p nativeview-tui-app -p nativeview-tui-shell)
  local toml pkg
  for toml in packages/modules/*/tui/Cargo.toml; do
    [ -f "$toml" ] || continue
    pkg="$(awk -F'"' '/^name = "/ { print $2; exit }' "$toml")"
    [ -n "$pkg" ] && tui_pkgs+=(-p "$pkg")
  done
  cargo clippy --locked --no-deps "${tui_pkgs[@]}" --all-targets -- -D warnings
  cargo clippy --locked --no-deps -p nativeview-backend-tui --features sixel --all-targets -- -D warnings
  cargo clippy --locked --no-deps -p nativeview-gpu-canvas-tui --features wgpu --all-targets -- -D warnings
  cargo clippy --locked --no-deps -p nativeview-shader-tui --features wgpu --all-targets -- -D warnings
  cargo clippy --locked --no-deps -p nativeview --features tui --all-targets -- -D warnings
  if cargo nextest --version >/dev/null 2>&1; then
    cargo nextest run --locked "${tui_pkgs[@]}" --no-fail-fast --no-tests=pass
    cargo nextest run --locked -p nativeview-backend-tui --features sixel --no-fail-fast --no-tests=pass
    cargo nextest run --locked -p nativeview-clipboard osc52 --no-fail-fast --no-tests=pass
    cargo nextest run --locked -p nativeview --features tui --no-fail-fast --no-tests=pass
  else
    cargo test --locked "${tui_pkgs[@]}"
    cargo test --locked -p nativeview-backend-tui --features sixel
    cargo test --locked -p nativeview-clipboard osc52
    cargo test --locked -p nativeview --features tui
  fi
  cargo build --locked -p nativeview-tui-shell --bin nativeview-tui-shell
  local tui_bin="$CARGO_TARGET_ROOT/debug/nativeview-tui-shell"
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*) tui_bin="${tui_bin}.exe" ;;
  esac
  "$tui_bin" --help >/dev/null
  "$tui_bin" --demo --screenshot - >/dev/null
}

suite_abi_codegen_parity() {
  cd "$REPO_ROOT"
  # One cargo invocation: even a no-op one fingerprints the whole xtask graph (~20 s under load).
  cargo build --locked -p nativeview-xtask
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen abi
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen abi --check
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen specs
  "$CARGO_TARGET_ROOT/debug/nativeview-xtask" codegen specs --check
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

# Feature combinations that `cargo nextest run --workspace` never builds on their own: Cargo unifies a
# crate's features across every package of one invocation, so a gate that only compiles with a
# sibling's features passes the workspace build and breaks `cargo check -p <crate>`.
suite_rust_feature_matrix() {
  cd "$REPO_ROOT"
  # `nativeview-ui` `haptics` forwards to `nativeview-primitives/haptics`; the primitive's feature
  # alone (unified in from another package) must not change the UI crate's `haptic` prop types.
  cargo check --locked -p nativeview-ui
  cargo check --locked -p nativeview-ui --features haptics
  cargo check --locked -p nativeview-ui --features nativeview-primitives/haptics
  cargo check --locked -p nativeview-ui --no-default-features
  cargo check --locked -p nativeview-ui --no-default-features --features haptics
  cargo check --locked -p nativeview-primitives --no-default-features --features button
  cargo check --locked -p nativeview-primitives --no-default-features --features button,haptics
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

# rustc_codegen_js (packages/tools/rustc-codegen-js): builds the backend dylib and the
# backend-compiled `core`/`alloc` sysroot, then compiles every example to JavaScript, runs it under
# node and diffs its output. The backend's Rust unit tests run with the workspace tests.
suite_codegen_js() {
  local pkg="$REPO_ROOT/packages/tools/rustc-codegen-js"
  "$pkg/scripts/build_sysroot.sh"
  SKIP_BUILD=1 "$pkg/scripts/test.sh"
  SKIP_BUILD=1 "$pkg/scripts/emit-test.sh"
}
