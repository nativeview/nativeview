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
  local -a skip=()
  # In CI the rules with known open findings have a suite of their own (`arch-debt`), which fails when
  # one grows; here they would hide every new violation of another rule.
  if [ -n "${CI:-}" ]; then
    while IFS= read -r name; do skip+=(--skip "$name"); done < <(
      sed -nE 's/^ +test: "([a-z_:]+)",$/\1/p' packages/tools/arch-invariants/src/debt.rs
    )
    [ "${#skip[@]}" -gt 0 ] || { echo "error: found no rules in arch-invariants/src/debt.rs" >&2; return 1; }
  fi
  cargo test --locked --no-fail-fast -p nativeview-arch-invariants --lib "${targets[@]}" -- ${skip[@]+"${skip[@]}"}
}

# The rules with known open findings (`arch-invariants/src/debt.rs`): prints their counts next to
# those of a base commit and fails when one grew. Base: `NV_PLACEMENT_BASE`, else the merge base with
# `origin/main`, on `main` itself the commits of the last 25 hours like `placement-growth.yml`.
suite_arch_debt() {
  cd "$REPO_ROOT"
  local base="${NV_PLACEMENT_BASE:-}" dir="$BUILD_ROOT/arch-debt-base" report="$BUILD_ROOT/arch-debt.md" rc=0
  [ -n "$base" ] || base="$(git merge-base HEAD origin/main)"
  [ "$base" != "$(git rev-parse HEAD)" ] || base="$(git rev-list -1 --before='25 hours ago' HEAD)"
  cargo build --locked -p nativeview-arch-invariants --example debt
  git worktree remove --force "$dir" 2>/dev/null || true
  git worktree add --detach "$dir" "$base"
  "$CARGO_TARGET_ROOT/debug/examples/debt" "$dir" | tee "$report" || rc=1
  git worktree remove --force "$dir"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    { printf '### Open architecture findings (base %s)\n\n' "${base:0:10}"; cat "$report"; } >> "$GITHUB_STEP_SUMMARY"
  fi
  return "$rc"
}

# [INV:module-scaffold-roundtrip]: the scaffold output laid over the tree passes every repository
# guard (~1.5 min: one full guard run per shape), and builds, lints and tests (`#[ignore]`d, ~1.5 min).
suite_module_scaffold_roundtrip() {
  cd "$REPO_ROOT"
  cargo test --locked -p nativeview-arch-invariants --test module_scaffold_roundtrip -- --include-ignored
}

suite_ast_grep() {
  cd "$REPO_ROOT"
  attempt ast-grep test
  attempt ast-grep scan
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
  # Cargo, not rustc, fails on a warning: with `-D warnings` no crate behind the first finding is
  # checked, so every run showed the findings of one more crate only.
  export RN_REACT_COMMON_DIR="$yoga_dir" CARGO_BUILD_WARNINGS=deny
  attempt cargo clippy --locked --keep-going --workspace -- --cap-lints warn
  # Tests may `unwrap` and `panic!` (clippy.toml), but Clippy takes helpers outside a `#[test]`
  # function for production code, so the second pass leaves those two lints to the first.
  attempt cargo clippy --locked --keep-going --workspace --all-targets -- \
    --cap-lints warn -A clippy::unwrap_used -A clippy::panic
  unset CARGO_BUILD_WARNINGS
  attempt cargo clippy --locked -p nativeview-ui --features spatial-focus --all-targets -- -D warnings
}

# Packages whose tests build further programs or drive windows and browsers. They take as long as all
# others together, so they are a suite of their own.
E2E_PACKAGES="nativeview-cli nativeview-codegen nativeview-docs-site nativeview-guest-wasm nativeview-skia-shell nativeview-xtask"

suite_rust_workspace_e2e() {
  cd "$REPO_ROOT"
  local pkg
  local -a selected=()
  for pkg in $E2E_PACKAGES; do selected+=(-p "$pkg"); done
  build_host_cdylibs
  run_all_tests "${selected[@]}"
}

suite_rust_workspace() {
  cd "$REPO_ROOT"
  local pkg
  local -a others=()
  for pkg in $E2E_PACKAGES; do others+=(--exclude "$pkg"); done
  local yoga_dir
  yoga_dir="$(bash "$REPO_ROOT/scripts/fetch-yoga.sh")"
  build_host_cdylibs  # the cdylib leaves have `test = false`: only a build links them
  RN_REACT_COMMON_DIR="$yoga_dir" NV_REQUIRE_YOGA=1 \
    attempt run_all_tests --workspace --exclude nativeview-arch-invariants "${others[@]}"
  attempt run_tests -p nativeview-backend-web-runtime --all-features
  attempt cargo test --locked -p nativeview-ui --features spatial-focus --test spatial_focus
  case "$OS_NAME" in
    MINGW*|MSYS*|CYGWIN*)
      # The WinHTTP transport is opt-in: no other command builds it.
      attempt run_tests -p nativeview-http --features https,native
      attempt cargo clippy --locked -p nativeview-http --features https,native --all-targets -- -D warnings
      ;;
  esac
}

# The packages cargo could not compile, from its output on stdin, one per line.
uncompiled_packages() {
  local esc=$'\033'
  sed "s/${esc}\[[0-9;]*m//g" |
    sed -nE -e 's/^error: could not compile `([^`]+)`.*/\1/p' \
      -e 's/^error: failed to run custom build command for `([^ `]+) .*/\1/p' | sort -u
}

# Builds and runs the tests of the packages the arguments select (`--workspace --exclude a`, or
# `-p a -p b`), then their doctests. With nextest every test has a process and a time limit of its own
# (.config/nextest.toml), so one that hangs fails alone; under `cargo test` it takes the whole run
# with it.
run_tests() {
  local rc=0
  if ! cargo nextest --version >/dev/null 2>&1; then
    cargo test --locked --no-fail-fast "$@"
    return
  fi
  cargo nextest run --locked --no-fail-fast --no-tests=pass ${CI:+--profile ci} "$@" || rc=1
  cargo test --locked --no-fail-fast --doc "$@" || rc=1
  return "$rc"
}

# `run_tests`, but Cargo runs no test at all while one target does not compile: then every compile
# error is listed and the remaining packages are tested.
run_all_tests() {
  local log="$BUILD_ROOT/workspace-test.log" failed pkg
  local -a rest=()
  if cargo build --locked --keep-going --tests "$@" 2>&1 | tee "$log"; [ "${PIPESTATUS[0]}" -eq 0 ]; then
    run_tests "$@"
    return
  fi
  failed="$(uncompiled_packages <"$log")"
  while IFS= read -r pkg; do rest+=("$pkg"); done < <(without_packages "$failed" "$@")
  echo "error: not compiled, so not tested:" $failed >&2
  [ "${#rest[@]}" -eq 0 ] || run_tests "${rest[@]}"
  return 1
}

# The package selection in `$2…` without the packages named in `$1`, one argument per line.
without_packages() {
  local failed=" $(printf '%s' "$1" | tr '\n' ' ') " pkg
  shift
  if [ "$1" = "--workspace" ]; then
    printf '%s\n' "$@"
    for pkg in $failed; do printf '%s\n' --exclude "$pkg"; done
    return 0
  fi
  while [ "$#" -gt 1 ]; do
    case "$failed" in *" $2 "*) ;; *) printf '%s\n' "$1" "$2" ;; esac
    shift 2
  done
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
  # `cargo test --workspace --exclude nativeview-arch-invariants`.
  cargo run -p nativeview-skia-shell -- --help >/dev/null
}

suite_skia_gpu_check() {
  cd "$REPO_ROOT"
  attempt cargo clippy --locked -p nativeview-backend-skia --features "$SKIA_GPU_FEATURE" -- -D warnings
  attempt cargo clippy --locked -p nativeview-backend-skia-desktop --features "$SKIA_GPU_FEATURE" -- -D warnings
  attempt cargo clippy --locked -p nativeview-skia-shell --features "$SKIA_GPU_FEATURE" -- -D warnings
}

suite_tui() {
  cd "$REPO_ROOT"
  local -a tui_pkgs=(-p nativeview-backend-tui -p nativeview-tui-shell)
  local toml pkg
  for toml in packages/modules/*/tui/Cargo.toml; do
    [ -f "$toml" ] || continue
    pkg="$(awk -F'"' '/^name = "/ { print $2; exit }' "$toml")"
    [ -n "$pkg" ] && tui_pkgs+=(-p "$pkg")
  done
  attempt cargo clippy --locked --no-deps "${tui_pkgs[@]}" --all-targets -- -D warnings
  attempt cargo clippy --locked --no-deps -p nativeview-backend-tui --features sixel --all-targets -- -D warnings
  attempt cargo clippy --locked --no-deps -p nativeview-gpu-canvas-tui --features wgpu --all-targets -- -D warnings
  attempt cargo clippy --locked --no-deps -p nativeview-shader-tui --features wgpu --all-targets -- -D warnings
  attempt cargo clippy --locked --no-deps -p nativeview --features tui --all-targets -- -D warnings
  if cargo nextest --version >/dev/null 2>&1; then
    attempt cargo nextest run --locked "${tui_pkgs[@]}" --no-fail-fast --no-tests=pass
    attempt cargo nextest run --locked -p nativeview-backend-tui --features sixel --no-fail-fast --no-tests=pass
    attempt cargo nextest run --locked -p nativeview-clipboard osc52 --no-fail-fast --no-tests=pass
    attempt cargo nextest run --locked -p nativeview --features tui --no-fail-fast --no-tests=pass
  else
    attempt cargo test --locked "${tui_pkgs[@]}"
    attempt cargo test --locked -p nativeview-backend-tui --features sixel
    attempt cargo test --locked -p nativeview-clipboard osc52
    attempt cargo test --locked -p nativeview --features tui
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
  attempt cargo check --locked -p nativeview-abi --target i686-linux-android
  attempt cargo check --locked -p nativeview-abi --target armv7-linux-androideabi
}

# Feature combinations that `cargo test --workspace` never builds on their own: Cargo unifies a
# crate's features across every package of one invocation, so a gate that only compiles with a
# sibling's features passes the workspace build and breaks `cargo check -p <crate>`.
suite_rust_feature_matrix() {
  cd "$REPO_ROOT"
  # `nativeview-ui` `haptics` forwards to `nativeview-primitives/haptics`; the primitive's feature
  # alone (unified in from another package) must not change the UI crate's `haptic` prop types.
  attempt cargo check --locked -p nativeview-ui
  attempt cargo check --locked -p nativeview-ui --features haptics
  attempt cargo check --locked -p nativeview-ui --features nativeview-primitives/haptics
  attempt cargo check --locked -p nativeview-ui --no-default-features
  attempt cargo check --locked -p nativeview-ui --no-default-features --features haptics
  attempt cargo check --locked -p nativeview-primitives --no-default-features --features button
  attempt cargo check --locked -p nativeview-primitives --no-default-features --features button,haptics
  attempt cargo check --locked -p nativeview-http-hyper --no-default-features --all-targets
  attempt cargo check --locked -p nativeview-http-hyper --no-default-features --features server --all-targets
  attempt cargo check --locked -p nativeview-http-hyper --no-default-features --features client --all-targets
  attempt cargo test --locked -p nativeview-http-hyper --no-default-features --doc
  attempt cargo test --locked -p nativeview-http-hyper --no-default-features --features server --doc
  attempt cargo test --locked -p nativeview-http-hyper --no-default-features --features client --doc
  # Web backend feature-gate matrix: `ssr`-only (server) and `hydrate`-only (client) builds.
  attempt cargo check --locked -p nativeview-backend-web --no-default-features --features ssr --all-targets
  attempt cargo check --locked -p nativeview-backend-web --no-default-features --features hydrate --all-targets
  RUSTDOCFLAGS="-D warnings" attempt cargo doc --locked --no-deps --document-private-items \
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
