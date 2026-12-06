# Iteration Speed & Tooling Playbook

Iteration speed is a hard architectural invariant of `native-view-engine`, not an afterthought. Every workflow has an explicit latency budget.

## 4-Tier Iteration Loop

| Tier | Trigger | Target Budget | Mechanism |
| :--- | :--- | :--- | :--- |
| **Tier 0: Headless Verification** | `cargo test` / `cargo nv inspect` | **< 300 ms** | Pure-Rust `nativeview-backend-headless` (`taffy` Flexbox + mutation log) + the C++20 `host-cxx` header-only suites via Ninja + `kache`/`ccache`. Zero Simulator/Xcode/Gradle. |
| **Tier 1: `view!` / Style Hot Patch** | Edit text, style, or layout props while `nv dev` runs | **< 50 ms** | WebSocket `HotPatchMsg::TemplatePatch` applied in-place to the running `nativeview-engine` / `nativeview-view` instance. Works on Desktop, Simulators, Emulators, and **physical iOS/Android devices**. |
| **Tier 2: Rust Logic Hot Swap** | Edit Rust component logic / state / handlers while `nv dev` runs | **150–400 ms** | Native Host Shell (iOS Simulator / Android Emulator / macOS Skia) is compiled **once**. `nv dev` rebuilds only the thin app `cdylib` (`examples/<app>`) with `kache` + `split-debuginfo=unpacked`, stamps a versioned `.dylib`/`.so`, and pushes `HotPatchMsg::DylibReload`. Host snapshots app state, `dlopen`s the new generation via `nv_get_interface` (`NvSurfaceApi` + `NvDevApi`), and restores state. (Compatible with `subsecond` in-place jump-table patching.) |
| **Tier 3: C++ Host Readers / Native Views** | Edit `packages/core/host-cxx` or `hosts/*` | **1–3 s** | `libnv_runtime` is built once; the C++ `host-cxx` readers are header-only, so Ninja + `kache`/`ccache` recompiles only the touched host sources. |

## Agentic Hot-Reload Loop (`nv dev wait` & Paired iOS Simulator)

Coding agents iterating on NV Rust UI (`examples/*`, `packages/ui`, workspace path deps) should keep one worktree-scoped `nv dev` daemon running instead of rebuilding/relaunching host shells on every edit:

```bash
# Start a worktree-isolated daemon (ephemeral ports, auto-watches transitive workspace path deps)
cargo nv dev --package nativeview-studio-workspace --pair --auto-ports   # or add --skia / --web

# One-time Simulator shell boot (skips aarch64-apple-ios-sim app cross-compile, auto-reads session.json)
cargo nv run -t ios-sim --pair-dev

# Inspect live endpoints, pair URI, events.jsonl path, and connected hosts
cargo nv dev status --json

# After saving an edit, block until compiled AND acknowledged by connected hosts
# (add `--require-host` to fail fast if 0 hosts are attached; exit 0=applied/built/noop, 1=build/host error, 2=timeout/not_running/no_hosts_connected/outside_watch_roots)
cargo nv dev wait examples/studio-workspace/src/lib.rs --require-host --json
```

**When hot reload covers an edit vs when to rebuild:**
- **Tier 1 (`< 50 ms`, zero recompile):** static text literals, `TypedStyle::...` literal chains, standalone numeric layout props.
- **Tier 2 (`150–400 ms`, automatic `cdylib` swap + state preserved):** Rust logic, signals, event handlers, new structs/fields/enums, edits in transitive workspace crates (`packages/ui/src`, etc.).
- **Tier 3 (host rebuild required — `nv dev wait` fails fast with `outside_watch_roots`):** `hosts/*`, `packages/core/host-*`, `packages/core/runtime`, `packages/core/abi`, native module leaves (`.m`/`.mm`/`.swift`/`.cpp`/`.kt`), `Cargo.toml` feature changes, and final PR verification.

Every `nv dev` session writes `<target_dir>/nv-dev/<xxh64(repo_root)>-<package>/{session.json,events.jsonl}` so parallel worktrees never collide, and connected hosts emit frame-commit acknowledgements (`HotPatchMsg::ReloadAck` on Skia/Web, `NvWireKind::FrameAck` on `nativeview-runtime`'s `scene_release` across all paired native hosts) so screenshots never race the render.

## Local Acceleration Configuration

1. **Compilation Caching:** Inherits global `rustc-wrapper = "kache"` and `HOST_CC/HOST_CXX = "kache cc/c++"`; every CMake suite configures through `cmake_configure`, which sets `ccache` as the C/C++/ObjC/ObjC++ compiler launcher when installed.
2. **Fast macOS Linking:** `.cargo/config.toml` sets `-C split-debuginfo=unpacked` to skip `dsymutil` on every dev rebuild.
3. **Workspace Dependency Profiles:** `Cargo.toml` compiles heavy dependencies (e.g. `taffy`, `serde`) with `opt-level = 2` while keeping workspace crates at `opt-level = 0` so runtime tests and benchmarks stay fast without slowing down incremental workspace compiles.
4. **One `CARGO_TARGET_DIR` and one `BUILD_ROOT` per worktree, never shared:** parallel worktrees that share a cargo target dir overwrite each other's artifacts (`nativeview_abi` / `nativeview_codegen` built from the other checkout), and a reused `BUILD_ROOT` keeps CMake build dirs whose cache points at another checkout (`CMAKE_HOME_DIRECTORY`), so a suite built and tested the other worktree's headers and ran its `cargo build`. Use a dir of the worktree's own, e.g. `export CARGO_TARGET_DIR="$PWD/target" BUILD_ROOT="$(mktemp -d)"` (or leave both unset: `<worktree>/target` and a fresh temp `BUILD_ROOT` are the defaults). Guards: every CMake suite configures through `cmake_configure` (`scripts/cmake-configure.sh`), which discards a build dir another source tree configured; `nv codegen abi` fails when its build embeds other templates than the checkout's `packages/core/codegen/templates` (`nativeview_codegen::verify_embedded_templates`); `scripts/check-all.sh` and `host-runtimes.sh` read dylibs from `$CARGO_TARGET_DIR`.
5. **kache escape hatch:** under heavy load kache can hang and sweep `incremental.kache-auto` dirs under running builds (kunobi-ninja/kache#2073, #1635), and it can replay a crate compiled in another worktree. When a build hangs, fails on missing incremental files or behaves as if built from other sources, rebuild without it: `RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo …` (per-target-dir, cold but reliable). Never work around a failure by sharing another worktree's target dir. Details in the kache entries of [UPSTREAM.md](UPSTREAM.md).
6. **Stage-by-Stage Telemetry:** Every committed frame records `FrameTiming` (`reconcile_us`, `encode_us`, `apply_us`, `layout_us`, `diff_us`, `mount_us`) and exports Chrome/Perfetto JSON traces (`cargo xtask bench --trace bench.trace.json`).
7. **Fast local source guards:** Run `cargo run --locked -p nativeview-arch-invariants --bin land-guards` to check placement growth (`NV_PLACEMENT_BASE..NV_PLACEMENT_HEAD`) plus backend/host production LOC ratchets without linking the full `placement` test dev-dependencies. The `placement-growth.yml` workflow checks every push to `main` in CI. For an uncommitted local run, pass justifications as `NV_PLACEMENT_GROWTH="<TABLE> <key>: <reason>;…"`.

## Cold worktree builds (`scripts/worktree-setup.sh`)

A new worktree starts with an empty `target/`, and the first `cargo test --workspace --no-run` compiles ~1,400 units (577 libs, 784 test/bin units, 63 build-script runs; the test/bin links are ~78 % of the unit time). `scripts/worktree-setup.sh` seeds it from a saved build of an earlier clean worktree:

```bash
scripts/worktree-setup.sh          # new worktree: restore seed, `codegen abi`, sync generated-file mtimes
scripts/worktree-setup.sh save     # after a finished build of a CLEAN worktree: store it as the seed
```

The seed lives in `~/.cache/native-view-engine/target-seed` (override: `NV_TARGET_SEED_DIR`) and holds `debug/{.fingerprint,build,deps}` plus the uplifted top-level files, never `incremental/`. Restore uses APFS clones (`cp -c -R -p`, 25 GB in ~45-65 s, no extra disk until written) into the worktree's *own* target dir, so the "never share a target dir" rule still holds.

Why it is exact (`scripts/worktree_seed.py`):

- Cargo decides freshness by comparing source mtimes with fingerprint mtimes; a checkout stamps every file "now", so every workspace crate looks dirty. The seed records `(git blob, mtime)` per tracked file and per gitignored generated file (`*.generated.*`, `generated/`). Restore gives a file the seed's mtime **only if its blob is byte-identical**; a changed file, or one edited after the seed's build (which gave it a newer mtime than the outputs), keeps a newer mtime and rebuilds with everything downstream.
- `rerun-if-changed=<dir>` takes the newest mtime in the subtree, so a directory gets the seed's mtime only if every file beneath it matches (a digest of the subtree is stored). Before `codegen` only tracked files are compared; generated files are synced in a second pass after `codegen` has recreated them.
- Fingerprints hash the rustc version, flags, features and profile, so a different toolchain/config rebuilds instead of reusing anything. Build-script `output`/`root-output`/`stderr` files that embed the seed's absolute target path are rewritten to the new path, **keeping their mtime** (a newer output marks every dependent dirty).
- `save` refuses a dirty worktree (tracked changes); only a finished build should be saved, and the dir swap is atomic.

Measured (`cargo test --workspace --no-run`, `nice -n 10`, kache on, third-party crates already in kache):

| Run | Wall | Load avg (1/5/15 min) |
| :--- | :--- | :--- |
| Cold, no seed: `codegen abi` + test build | 260 s + 1,187 s = **1,447 s** (user 1,284 s, sys 269 s of the build) | 118-132 |
| Seeded, first attempt (generated files and `rerun-if-changed` directories not yet synced; build-script outputs touched) | restore 54 s + codegen 161 s + build 485 s = **700 s** | 115-200 |
| Seeded, final script | restore 45-66 s + codegen + build 8-12 min; a repeat build in the same worktree: no compiles | 130-200 |

Residual cost after seeding: `nativeview-runtime` is rebuilt once ("info of dependency `nativeview-abi` changed", cause not found) with its ~28 dependents (shortcuts, tv, ui, xtask, examples, ...), i.e. ~29 rustc runs of 454 fresh units, mostly kache hits. The runs are very noisy at load 130-200; a quiet-machine number was not collected. Cached cargo warnings in the seed's `.fingerprint` replay the seed worktree's paths (cosmetic).

kache facts (2.5.0, measured from `~/Library/Caches/kache/events.jsonl`, 3.2k events): third-party crates hit 82 % (1,532 hits vs 227 misses); workspace crates hit 38 % (384 vs 601) because different worktrees really have different sources. kache already passes `--remap-path-prefix` for the workspace/target/home, so absolute paths are not why workspace crates miss. Under load kache's own overhead doubles a miss (`elapsed` 13,157 s vs `compile_time` 5,881 s summed), `kache stats`/`doctor` hang for minutes at load > 100, and its rustc wrapper was seen dying without a diagnostic (`could not compile ... process didn't exit successfully`) mid-build. sccache was not evaluated.

## Verification Gates (`scripts/check-all.sh`)

| Gate | Command | Runs | Warm wall time |
| :--- | :--- | :--- | :--- |
| **Quick (pre-landing)** | `./scripts/check-all.sh --quick` | Core tier + diff-selected platform suites | ~10 min warm (599 s measured at load avg 85; core tier only) |
| **Full** | `./scripts/check-all.sh` | Every suite the machine has a toolchain for | 30+ min |
| **CI** | `.github/workflows/ci.yml` | Every suite on Linux / macOS / Windows runners | — |

- **Core tier (always in quick):** arch invariants (minus the scaffold roundtrip), ABI codegen + `--check` parity, ABI layout checks, host-cxx (ASan/UBSan) and host-ts runtimes, Clippy `--workspace --all-targets` (type-checks every bench), workspace tests + feature variants, and, in a **background lane** concurrent with the cargo lane, ast-grep `test` + `scan`, `cargo deny check`, host-ts and the Python script tests. Cargo stages stay sequential in the foreground: they serialize on the target-dir lock anyway, and one build at a time bounds memory.
- **Platform tier (diff-selected in quick):** each suite owns path globs (`suite_paths` in `scripts/check-select.sh`); quick runs it only when `git diff <merge-base with --base, default origin/main>` plus uncommitted and untracked files (both sides of a move) touch one, and prints `[quick] <suite> selected: diff touches <file>`. Otherwise the summary shows `SKIP full gate only`. Force suites with `--with android,swiftui` (`--with all` = full coverage at quick ordering). Ids: `scaffold bench host-swift host-java host-dart skia rpc wasm wasip2 web-e2e windows qt gtk native-modules os-modules macos ios android-jni android swiftui flutter`. A typo in an id exits 2 instead of skipping; without a merge-base (shallow clone, wrong `--base`) every platform suite runs.
- **Why the split is safe:** shared core inputs (`packages/core/{abi,codegen,runtime,host-cxx}`) are covered in quick by codegen parity and the host-cxx/ts runtimes; their platform consumers (Gradle/Compose, Xcode/SwiftUI, Flutter, MinGW, Qt/GTK, WASM bundle + CDP E2E, Criterion runs, the `nv new module` compile roundtrip) run in the full gate and CI. Add a path glob to `suite_paths` when a suite gains an input outside its globs; `scripts/tests/test_check_select.py` checks every `quick_skip` id in `check-all.sh` is known.
- **Stage cache (`scripts/check-cache.sh`):** a stage that passed is recorded in `target/nv-check-cache/` under its fingerprint: the git tree of the whole worktree (tracked + untracked non-ignored files, uncommitted content included, via a scratch index + `write-tree`), the environment (`rustc -vV` and installed targets; real path/size/mtime of cmake, ninja, clang, node, swift, wasm-bindgen, Chrome, …; the Xcode and SDK in use via `SDKSettings.json`, so Command Line Tools updates count; `~/.cargo/config*`; every `RUST*` / `CARGO_*` / `CMAKE_*` / compiler / SDK / `NV_*` variable except the gate's own scheduling knobs; gitignored dependency resolutions: `pubspec.lock`, `package-lock.json`, `node_modules/.package-lock.json`, `.dart_tool/package_config.json`, `Package.resolved`, … by content), the gate mode and the stage name. A re-run with the same fingerprint prints `PASS cached` without running the stage; any changed byte re-runs it. Passes are recorded at the end of the gate, and only when the tree is unchanged and no fingerprinted file was written while the gate ran (mtime vs a stamp taken before the snapshot), so a change reverted mid-run caches nothing. Quick accepts a full-gate pass, never the reverse. Never cached: `ABI codegen parity` (its gitignored outputs feed later stages) and `Web WASM E2E (CDP, existing pkg/)` (it tests a prebuilt gitignored bundle). `cargo-deny audit` keys on the UTC day too (its advisory database changes without the tree). Snapshot trees go to `target/nv-check-cache/objects` (the repository's objects as alternates; dropped above 512 MiB), never into `.git/objects`. `--no-cache` runs everything.
- **Affected workspace tests (quick):** `Rust workspace` runs `cargo nextest` (test binaries in parallel) over the packages changed since the stage's last green tree under the same environment fingerprint (else since the merge-base) plus their reverse dependencies (`scripts/check_affected.py`), and the doctests of those with a doctest-capable lib. Cross-package reads count: relative literals in Rust sources (`include_str!("../../x")` against the file, `"../fixtures"` / `rerun-if-changed=../x` against the manifest dir) make the reader (and its dependents) depend on that path; packages that compute repo paths at runtime (`.join("..")`, `workspace_root`, `repo_root`, `CARGO_MANIFEST_DIR` walked up with `.parent()`) are selected on every change. Any `Cargo.toml` / `Cargo.lock` change (feature unification), a changed file outside every package that no package reads, or an empty diff selects every package. The build stays workspace-wide, so feature sets never differ from Clippy's. The full gate and CI run `cargo test --workspace`.
- **Persistent build dirs:** CMake / SwiftPM outputs live in `target/nv-check-build/` (Ninja + ccache), so host-cxx and the native hosts rebuild incrementally; a second gate in the same worktree builds in a temp dir (an `flock` on fd 9 of `target/nv-check-build.flock`, which the kernel drops however the gate ends). INT / TERM stop the running suite's whole process tree (cargo, rustc, ninja), not just its shell.
- **Load-aware jobs:** `CARGO_BUILD_JOBS`, `CMAKE_BUILD_PARALLEL_LEVEL` and `NEXTEST_TEST_THREADS` default to the CPUs the 1-minute load average leaves idle, at least half of them: far above the CPU count the scheduler shares time per runnable thread, so fewer jobs only slow the gate. Set them to override. `CCACHE_BASEDIR` / `CCACHE_NOHASHDIR` make ccache hit across worktrees (it hashed absolute paths: 29 % hits before).
- **Fewer cargo invocations:** even a no-op `cargo` call fingerprints the whole graph (~20 s at load 160), so stages build once and run binaries directly (codegen builds xtask once, then runs generate and `--check`).
- **Timing:** every suite records its wall time in the summary table (`cached` for a cache hit); the totals line prints the gate's wall time. Profile a slow stage before moving it out of quick.

## Canonical Build, Test & Benchmark Commands

```bash
# Rust workspace tests, Clippy gate, ABI drift check, and benchmarks
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run --locked -p nativeview-xtask -- codegen abi --check

# New capability module: render, then the roundtrip guard (structural ~3 s; ignored full ~1.5 min warm)
cargo run -p nativeview-xtask -- new module ambient-light --summary "Ambient light readings" --leaves web,skia,apple,android,cxx,dart --spec direct
cargo test --locked -p nativeview-arch-invariants --test module_scaffold_roundtrip -- --include-ignored
cargo bench --workspace
cargo xtask bench

# Build nativeview-example-kitchen-sink cdylib (Tier-2 hot-swap & native host embedding)
cargo build -p nativeview-example-kitchen-sink

# C++20 host-cxx CTest & SceneReader benchmark (JSON for `cargo nv bench capture --cxx-bin`)
cmake -S packages/core/host-cxx -B packages/core/host-cxx/build -G Ninja \
  -DNV_HOST_CXX_BUILD_BENCH=ON -DCMAKE_BUILD_TYPE=Release \
  && cmake --build packages/core/host-cxx/build \
  && ctest --test-dir packages/core/host-cxx/build --output-on-failure
./packages/core/host-cxx/build/nv_host_cxx_bench --json

# macOS AppKit host CTest
cmake -S hosts/macos-shell -B hosts/macos-shell/build -G Ninja \
  && cmake --build hosts/macos-shell/build \
  && ctest --test-dir hosts/macos-shell/build --output-on-failure

# Desktop C++ backend standalone builds (`-DNV_MODULES=""`) & thin shell CTests:
cmake -S packages/backends/qt -B build/backend-qt -G Ninja -DNV_MODULES="" && cmake --build build/backend-qt
cmake -S packages/backends/gtk -B build/backend-gtk -G Ninja -DNV_MODULES="" && cmake --build build/backend-gtk
cmake -S hosts/qt-shell -B build/qt-shell -G Ninja && cmake --build build/qt-shell && ctest --test-dir build/qt-shell --output-on-failure
cmake -S hosts/gtk-shell -B build/gtk-shell -G Ninja && cmake --build build/gtk-shell && ctest --test-dir build/gtk-shell --output-on-failure

# Windows host cross-build off Windows (MinGW-w64 GCC -Wall -Wextra -Werror; compile + link only):
# `brew install mingw-w64` / `apt install mingw-w64`, `rustup target add x86_64-pc-windows-gnu`
cmake -S hosts/windows-shell -B build/windows-shell-mingw -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
  && cmake --build build/windows-shell-mingw

# iOS Simulator SDK Objective-C++ syntax check
xcrun --sdk iphonesimulator clang++ -std=c++20 -fobjc-arc -fsyntax-only \
  -Ipackages/core/host-cxx/include -Ipackages/backends/apple -Ihosts/ios-shell \
  hosts/ios-shell/RCTNvComponentView.mm

# Apple, SwiftUI backend, standard Swift pack & Flutter backend/pack tests
swift test --package-path packages/backends/apple
swift test --package-path packages/backends/swiftui
swift test --package-path packages/packs/standard-swift
(cd packages/backends/flutter && flutter test)
(cd packages/packs/standard-flutter && flutter test)

# Skia desktop host tests & CLI launch
cargo test -p nativeview-backend-skia -p nativeview-skia-shell
cargo run -p nativeview-skia-shell -- target/debug/libnativeview_example_kitchen_sink.dylib --no-ws

# Web WASM host unit tests, wasm32 compile check, bundle, and headless Chrome E2E
cargo test --locked -p nativeview-backend-web -p nativeview-web-shell \
  && cargo check --locked -p nativeview-web-shell --target wasm32-unknown-unknown
./hosts/web-shell/build.sh            # pkg/{studio,kitchen-sink,dev}; `--dev` = stable debug, `dev` = one bundle
node hosts/web-shell/e2e/run_e2e.mjs --no-screenshot
```
