# Iteration Speed & Tooling Playbook

Iteration speed is a hard architectural invariant of `native-view-engine`, not an afterthought. Every workflow has an explicit latency budget.

## 4-Tier Iteration Loop

| Tier | Trigger | Target Budget | Mechanism |
| :--- | :--- | :--- | :--- |
| **Tier 0: Headless Verification** | `cargo test` / `cargo nve inspect` | **< 300 ms** | Pure-Rust `nve-backend-headless` (`taffy` Flexbox + mutation log) + the C++20 `host-cxx` header-only suites via Ninja + `kache`/`ccache`. Zero Simulator/Xcode/Gradle. |
| **Tier 1: RSX / Style Hot Patch** | Edit text, style, or layout props while `nve dev` runs | **< 50 ms** | WebSocket `HotPatchMsg::TemplatePatch` applied in-place to the running `nve-engine` / `nve-dioxus` instance. Works on Desktop, Simulators, Emulators, and **physical iOS/Android devices**. |
| **Tier 2: Rust Logic Hot Swap** | Edit Rust component logic / state / handlers while `nve dev` runs | **150–400 ms** | Native Host Shell (iOS Simulator / Android Emulator / macOS Skia) is compiled **once**. `nve dev` rebuilds only the thin app `cdylib` (`examples/<app>`) with `kache` + `split-debuginfo=unpacked`, stamps a versioned `.dylib`/`.so`, and pushes `HotPatchMsg::DylibReload`. Host snapshots app state, `dlopen`s the new generation via `nve_get_interface` (`NveSurfaceApi` + `NveDevApi`), and restores state. (Compatible with `subsecond` in-place jump-table patching.) |
| **Tier 3: C++ Host Readers / Native Views** | Edit `packages/core/host-cxx` or `hosts/*` | **1–3 s** | `libnve_runtime` is built once; the C++ `host-cxx` readers are header-only, so Ninja + `kache`/`ccache` recompiles only the touched host sources. |

## Agentic Hot-Reload Loop (`nve dev wait` & Paired iOS Simulator)

Coding agents iterating on NVE Rust UI (`examples/*`, `packages/ui`, workspace path deps) should keep one worktree-scoped `nve dev` daemon running instead of rebuilding/relaunching host shells on every edit:

```bash
# Start a worktree-isolated daemon (ephemeral ports, auto-watches transitive workspace path deps)
cargo nve dev --package nve-studio-workspace --pair --auto-ports   # or add --skia / --web

# One-time Simulator shell boot (skips aarch64-apple-ios-sim app cross-compile, auto-reads session.json)
cargo nve run -t ios-sim --pair-dev

# Inspect live endpoints, pair URI, events.jsonl path, and connected hosts
cargo nve dev status --json

# After saving an edit, block until compiled AND acknowledged by connected hosts
# (add `--require-host` to fail fast if 0 hosts are attached; exit 0=applied/built/noop, 1=build/host error, 2=timeout/not_running/no_hosts_connected/outside_watch_roots)
cargo nve dev wait examples/studio-workspace/src/lib.rs --require-host --json
```

**When hot reload covers an edit vs when to rebuild:**
- **Tier 1 (`< 50 ms`, zero recompile):** static text literals, `TypedStyle::...` literal chains, standalone numeric layout props.
- **Tier 2 (`150–400 ms`, automatic `cdylib` swap + state preserved):** Rust logic, signals, event handlers, new structs/fields/enums, edits in transitive workspace crates (`packages/ui/src`, etc.).
- **Tier 3 (host rebuild required — `nve dev wait` fails fast with `outside_watch_roots`):** `hosts/*`, `packages/core/host-*`, `packages/core/runtime`, `packages/core/abi`, native module leaves (`.m`/`.mm`/`.swift`/`.cpp`/`.kt`), `Cargo.toml` feature changes, and final PR verification.

Every `nve dev` session writes `<target_dir>/nve-dev/<xxh64(repo_root)>-<package>/{session.json,events.jsonl}` so parallel worktrees never collide, and connected hosts emit frame-commit acknowledgements (`HotPatchMsg::ReloadAck` on Skia/Web, `NveWireKind::FrameAck` on `nve-runtime`'s `scene_release` across all paired native hosts) so screenshots never race the render.

## Local Acceleration Configuration

1. **Compilation Caching:** Inherits global `rustc-wrapper = "kache"` and `HOST_CC/HOST_CXX = "kache cc/c++"`; every CMake suite configures through `cmake_configure`, which sets `ccache` as the C/C++/ObjC/ObjC++ compiler launcher when installed.
2. **Fast macOS Linking:** `.cargo/config.toml` sets `-C split-debuginfo=unpacked` to skip `dsymutil` on every dev rebuild.
3. **Workspace Dependency Profiles:** `Cargo.toml` compiles heavy dependencies (e.g. `taffy`, `serde`) with `opt-level = 2` while keeping workspace crates at `opt-level = 0` so runtime tests and benchmarks stay fast without slowing down incremental workspace compiles.
4. **One `CARGO_TARGET_DIR` and one `BUILD_ROOT` per worktree, never shared:** parallel worktrees that share a cargo target dir overwrite each other's artifacts (`nve_abi` / `nve_codegen` built from the other checkout), and a reused `BUILD_ROOT` keeps CMake build dirs whose cache points at another checkout (`CMAKE_HOME_DIRECTORY`), so a suite built and tested the other worktree's headers and ran its `cargo build`. Use a dir of the worktree's own, e.g. `export CARGO_TARGET_DIR="$PWD/target" BUILD_ROOT="$(mktemp -d)"` (or leave both unset: `<worktree>/target` and a fresh temp `BUILD_ROOT` are the defaults). Guards: every CMake suite configures through `cmake_configure` (`scripts/cmake-configure.sh`), which discards a build dir another source tree configured; `nve codegen abi` fails when its build embeds other templates than the checkout's `packages/core/codegen/templates` (`nve_codegen::verify_embedded_templates`); `scripts/check-all.sh` and `host-runtimes.sh` read dylibs from `$CARGO_TARGET_DIR`.
5. **kache escape hatch:** under heavy load kache can hang and sweep `incremental.kache-auto` dirs under running builds (kunobi-ninja/kache#2073, #1635), and it can replay a crate compiled in another worktree. When a build hangs, fails on missing incremental files or behaves as if built from other sources, rebuild without it: `RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo …` (per-target-dir, cold but reliable). Never work around a failure by sharing another worktree's target dir. Details in the kache entries of [UPSTREAM.md](UPSTREAM.md).
6. **Stage-by-Stage Telemetry:** Every committed frame records `FrameTiming` (`reconcile_us`, `encode_us`, `apply_us`, `layout_us`, `diff_us`, `mount_us`) and exports Chrome/Perfetto JSON traces (`cargo nve bench --trace bench.trace.json`).
7. **Landing gate:** `scripts/land-check.sh install` once per clone (`core.hooksPath = scripts/hooks`). The `pre-push` hook only calls `scripts/land-check.sh hook`, which, in its snapshot worktree of the exact pushed commit (own warm `target/`, no `RUSTC_WRAPPER`, `CARGO_INCREMENTAL=1`), runs `cargo check --workspace --all-targets`, the source guards (`nve-arch-invariants` bin `land-guards`: placement growth with `NVE_PLACEMENT_BASE` = the remote `main` the push replaces and `NVE_PLACEMENT_HEAD` = the pushed commit, so a grown placement table without a `Placement-Growth:` trailer is refused before it lands, plus the backend / host production LOC ratchets) and the consumer suites of changed shared host paths, then prints each phase's wall time. The guards are a bin, not the `placement` test, because a test target links every dev-dependency (nve-cli, every backend, the UI kit). A hook run gives up as soon as the remote `main` moves (checked every 30 s while it waits for the gate lock, and before and after the build), since the server updates `main` only from the value the push started with and would refuse it anyway. Suites stay serial: they all build `nve-runtime` into one `libnve_runtime.a` with different features. `scripts/land-check.sh run` checks the same range against `origin/main` before pushing, and the `placement-growth.yml` workflow re-checks each push. For an uncommitted local run, pass justifications as `NVE_PLACEMENT_GROWTH="<TABLE> <key>: <reason>;…"`.

## Canonical Build, Test & Benchmark Commands

```bash
# Rust workspace tests, Clippy gate, ABI drift check, and benchmarks
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run --locked -p nve-cli -- codegen abi --check

# New capability module: render, then the roundtrip guard (structural ~3 s; ignored full ~1.5 min warm)
cargo run -p nve-cli -- new module ambient-light --summary "Ambient light readings" --leaves web,skia,apple,android,cxx,dart --spec direct
cargo test --locked -p nve-arch-invariants --test module_scaffold_roundtrip -- --include-ignored
cargo bench --workspace
cargo nve bench

# Build nve-example-kitchen-sink cdylib (Tier-2 hot-swap & native host embedding)
cargo build -p nve-example-kitchen-sink

# C++20 host-cxx CTest & SceneReader benchmark (JSON for `cargo nve bench capture --cxx-bin`)
cmake -S packages/core/host-cxx -B packages/core/host-cxx/build -G Ninja \
  -DNVE_HOST_CXX_BUILD_BENCH=ON -DCMAKE_BUILD_TYPE=Release \
  && cmake --build packages/core/host-cxx/build \
  && ctest --test-dir packages/core/host-cxx/build --output-on-failure
./packages/core/host-cxx/build/nve_host_cxx_bench --json

# macOS AppKit host CTest
cmake -S hosts/macos-shell -B hosts/macos-shell/build -G Ninja \
  && cmake --build hosts/macos-shell/build \
  && ctest --test-dir hosts/macos-shell/build --output-on-failure

# Windows host cross-build off Windows (MinGW-w64 GCC -Wall -Wextra -Werror; compile + link only):
# `brew install mingw-w64` / `apt install mingw-w64`, `rustup target add x86_64-pc-windows-gnu`
cmake -S hosts/windows-shell -B build/windows-shell-mingw -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$PWD/cxx/cmake/toolchains/mingw-w64-x86_64.cmake" \
  && cmake --build build/windows-shell-mingw

# iOS Simulator SDK Objective-C++ syntax check
xcrun --sdk iphonesimulator clang++ -std=c++20 -fobjc-arc -fsyntax-only \
  -Ipackages/core/host-cxx/include -Ihosts/apple-common -Ihosts/ios-shell \
  hosts/ios-shell/RCTNveComponentView.mm

# SwiftUI host kit & Flutter plugin tests
swift test --package-path hosts/swiftui-kit
(cd hosts/flutter-plugin && flutter test)

# Skia desktop host tests & CLI launch
cargo test -p nve-backend-skia -p nve-skia-shell
cargo run -p nve-skia-shell -- target/debug/libnve_example_kitchen_sink.dylib --no-ws

# Web WASM host unit tests, wasm32 compile check, bundle, and headless Chrome E2E
cargo test --locked -p nve-backend-web -p nve-web-shell \
  && cargo check --locked -p nve-web-shell --target wasm32-unknown-unknown
./hosts/web-shell/build.sh            # pkg/{studio,kitchen-sink,dev}; `--dev` = stable debug, `dev` = one bundle
node hosts/web-shell/e2e/run_e2e.mjs --no-screenshot
```
