# Iteration Speed & Tooling Playbook

Iteration speed is a hard architectural invariant of `native-view-engine`, not an afterthought. Every workflow has an explicit latency budget.

## 4-Tier Iteration Loop

| Tier | Trigger | Target Budget | Mechanism |
| :--- | :--- | :--- | :--- |
| **Tier 0: Headless Verification** | `cargo test` / `cargo nv inspect` | **< 300 ms** | Pure-Rust `nativeview-backend-headless` (`taffy` Flexbox + mutation log) + the C++20 `host-cxx` header-only suites via Ninja + `kache`/`ccache`. Zero Simulator/Xcode/Gradle. |
| **Tier 1: `view!` / Style Hot Patch** | Edit text, style, or layout props while `nv dev` runs | **< 50 ms** | `nv` compares the source of the build with the source of now (`nativeview_edit::live_edits`) and sends what differs by place in one `HotPatchMsg::SourceEdits`. The running app writes the new classes, texts, and values at these places (`nativeview-view`, `origins` feature). Works on Desktop, Simulators, Emulators, and **physical iOS/Android devices**. |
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
- **Tier 1 (`< 50 ms`, zero recompile):** class strings (`class: ".."`, `tw!`, `recipe!`), builder calls behind `TypedStyle::new()` with literal arguments, texts in `view!` (their expressions can move or go, a new one needs Tier 2), and literal values of `Node`, `LeafNode`, and `Text` such as `opacity: 0.5`.
- **Tier 2 (`150–400 ms`, automatic `cdylib` swap + state preserved):** Rust logic, signals, event handlers, new structs/fields/enums, edits in transitive workspace crates (packages/ui/src, etc.).
- **Tier 3 (host rebuild required — `nv dev wait` fails fast with `outside_watch_roots`):** `hosts/*`, `packages/core/host-*`, `packages/core/runtime`, `packages/core/abi`, native module leaves (`.m`/`.mm`/`.swift`/`.cpp`/`.kt`), `Cargo.toml` feature changes, and final PR verification.

**Shared simulators run the last installed build.** Every worktree installs an example under the same bundle id, so a failed or timed-out `agent-device install` leaves another checkout's (often older) build in place, and `open --relaunch` runs that one. Before judging live behavior on a Simulator, check that the installed bundle is yours:

```bash
APP=target/nv-apps/<app>/ios-sim/<app>.app
C=$(xcrun simctl get_app_container <udid> <bundle-id>)
cmp "$C/libnv_app.dylib" "$APP/libnv_app.dylib" && cmp "$C/<app>" "$APP/<app>" && echo "installed build is this checkout's"
```

Every `nv dev` session writes `<target_dir>/nv-dev/<xxh64(repo_root)>-<package>/{session.json,events.jsonl}` so parallel worktrees never collide, and connected hosts emit frame-commit acknowledgements (`HotPatchMsg::ReloadAck` on Skia/Web, `NvWireKind::FrameAck` on `nativeview-runtime`'s `scene_release` across all paired native hosts) so screenshots never race the render.

## Local Acceleration Configuration

1. **Compilation Caching:** Rust goes through the `cargo` on `PATH` (item 6); every CMake suite configures through `cmake_configure`, which sets `ccache` as the C/C++/ObjC/ObjC++ compiler launcher when installed.
2. **Fast macOS Linking:** `.cargo/config.toml` sets `-C split-debuginfo=unpacked` to skip `dsymutil` on every dev rebuild.
3. **Features stay per selection (no `resolver.feature-unification = "workspace"`):** builds here depend on resolving only the selected packages' features: wasm guests and Direct-FFI modules leave out `web-dom` / `wasm-bindgen`, Companion picks one guest engine per target, `--wire off` drops `nativeview-wire` + `tokio`, web bundles leave out `taffy` / `ssr`, and the feature-matrix gates and `arch-invariants` (guppy, which models `selected`) test those subsets. Workspace unification broke all of them (tried in e5deeba45b). The price is that one crate can be built in several feature variants across `-p` selections; `cargo-hakari`'s dev-only `nativeview-workspace-hack` unifies third-party features for tests, and `flint sweep` caps the stale variants a worktree accumulates.
4. **Workspace Dependency Profiles:** `Cargo.toml` compiles heavy dependencies (e.g. `taffy`, `serde`) with `opt-level = 2` while keeping workspace crates at `opt-level = 0` so runtime tests and benchmarks stay fast without slowing down incremental workspace compiles.
5. **One `CARGO_TARGET_DIR` and one `BUILD_ROOT` per worktree, never shared:** parallel worktrees that share a cargo target dir overwrite each other's artifacts (`nativeview_abi` / `nativeview_codegen` built from the other checkout), and a reused `BUILD_ROOT` keeps CMake build dirs whose cache points at another checkout (`CMAKE_HOME_DIRECTORY`), so a suite built and tested the other worktree's headers and ran its `cargo build`. Use a dir of the worktree's own, e.g. `export CARGO_TARGET_DIR="$PWD/target" BUILD_ROOT="$(mktemp -d)"` (or leave both unset: `<worktree>/target` and a fresh temp `BUILD_ROOT` are the defaults). Guards: every CMake suite configures through `cmake_configure` (`scripts/cmake-configure.sh`), which discards a build dir another source tree configured; `cargo xtask codegen abi` fails when its build embeds other templates than the checkout's `packages/core/codegen/templates` (`nativeview_codegen::verify_embedded_templates`); `scripts/check-all.sh` and `host-runtimes.sh` read dylibs from `$CARGO_TARGET_DIR`.
6. **One `cargo` for scripts and agents:** `scripts/lib/cargo.sh` (`nv_cargo`) runs the `cargo` on `PATH` and picks no build tool of its own. On a machine that runs many worktrees, put a [`flint`](https://github.com/Ataraxy-Labs/flint) shim named `cargo` first on `PATH`: flint shares one CPU budget between all concurrent builds and clones finished crates from one store into every worktree's own target dir. Do not mix in a second accelerator (each has its own scheduler and store, so two of them oversubscribe the CPU and compile everything twice), and do not pass `-j`: the budget already adapts to the number of running builds, and a fixed `-j` only slows a build that runs alone. `kache` stays the CI cache; locally it can hang under load and replay a crate compiled in another worktree (kunobi-ninja/kache#2073, #1635). Details in [UPSTREAM.md](UPSTREAM.md).
7. **Stage-by-Stage Telemetry:** Every committed frame records `FrameTiming` (`reconcile_us`, `encode_us`, `apply_us`, `layout_us`, `diff_us`, `mount_us`) and exports Chrome/Perfetto JSON traces (`cargo xtask bench --trace bench.trace.json`).
8. **Placement growth:** `placement-growth.yml` checks the nightly commit window on `main` (skipping when `packages/tools/arch-invariants` did not change) and `ci.yml` checks pull requests; locally the arch-invariants `placement` tests check `NV_PLACEMENT_BASE..NV_PLACEMENT_HEAD` (for an uncommitted run pass justifications as `NV_PLACEMENT_GROWTH="<TABLE> <key>: <reason>;…"`).

## Cold worktree builds (`scripts/worktree-setup.sh`)

A new worktree starts with an empty `target/`, and the first `cargo test --workspace --no-run` compiles ~1,400 units (577 libs, 784 test/bin units, 63 build-script runs; the test/bin links are ~78 % of the unit time). `scripts/worktree-setup.sh` seeds it from a saved build of an earlier clean worktree:

```bash
scripts/worktree-setup.sh          # new worktree: restore seed, `codegen abi`, sync generated-file mtimes
scripts/worktree-setup.sh save     # after a finished build of a CLEAN worktree: store it as the seed
scripts/worktree-setup.sh refresh  # build origin/main in a checkout of its own and store that (nightly job)
```

The seed lives in `~/.cache/native-view-engine/target-seed` (override: `NV_TARGET_SEED_DIR`) and holds `debug/build` (every unit with its fingerprint) plus the uplifted top-level files, never `incremental/`. Restore uses APFS clones (`cp -c -R -p`, 25 GB in ~45-65 s, no extra disk until written) into the worktree's *own* target dir, so the "never share a target dir" rule still holds.

Why it is exact (`cargo repo seed`, [seed.rs](../packages/tools/repo-tools/src/dev/seed.rs)):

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

## Remote Build Cache (Public GHCR OCI Default + Optional Self-Hosted S3/R2)

Shared prebuilt Rust `.rlib`/`.rmeta` artifacts are distributed via [`kunobi-ninja/kache`](https://github.com/kunobi-ninja/kache) (`2.5.0`), pinned to `rust-toolchain.toml` (`nightly-2026-12-17`) and portable `.cargo/config.toml` `rustflags` so cache keys match across CI runners, local checkouts, and external downstream apps.

### Default Backend: Free Public GHCR OCI (`ghcr.io/nativeview/kache-cache`)

By default, CI, `nv`, and `scripts/worktree-setup.sh` use `kache 2.5.0`'s native `type = "oci"` backend backed by the public GitHub Container Registry package `ghcr.io/nativeview/kache-cache` (prefix `nativeview/v1`):

- **Zero billing risk & zero pull auth:** Public GHCR packages are free for open-source repositories and require no credentials or Docker login for pulls. Leave `KACHE_OCI_USERNAME`, `KACHE_OCI_PASSWORD`, and `KACHE_OCI_TOKEN` unset for anonymous pulls (setting any of them to an empty string `""` breaks kache OCI auth).
- **Automatic in `nv` & worktrees:**
  - `nv dev`, `nv build`, `nv run`, and `nv xcframework` automatically write `<cache_dir>/nativeview/kache-public-oci.toml` (inheriting `local_max_size` / `modified_input_guard` from global kache config) and pass `KACHE_CONFIG` + `RUSTC_WRAPPER=kache` whenever `kache` is in `PATH` and no user/project/CI remote is configured (opt out with `NV_NO_REMOTE_CACHE=1` or `KACHE_DISABLED=1`).
  - `scripts/worktree-setup.sh` auto-configures global read-only OCI `ghcr.io/nativeview/kache-cache` when no remote is configured yet (opt out with `NV_SKIP_KACHE_SYNC=1` or `NV_NO_REMOTE_CACHE=1`).
  - Run `nv cache setup` (no flags) once to write global `~/.config/kache/config.toml` for plain `cargo` invocations too.
- **O(1) on-demand pulls:** OCI registries do not support prefix listing, so `kache` fetches exact artifact keys on demand during `cargo build`. Neither CI nor `scripts/worktree-setup.sh` nor `nv cache pull` runs `kache sync --pull` against OCI remotes.
- **CI writes & 30-day pruning:** `.github/actions/setup-kache` isolates CI config to `KACHE_CONFIG="${RUNNER_TEMP}/kache-ci.toml"` (preventing untrusted checkout `.kache.toml` files from overriding CI config), sets `CARGO_INCREMENTAL=0` and `KACHE_GITHUB_WRITES=schedule` on writable jobs, and authenticates only protected `main` / `warm-cache.yml` jobs with `GITHUB_TOKEN` (`packages: write`). Writable jobs run `kache daemon stop || true` at job end to flush all workspace and third-party dependency uploads. `.github/workflows/warm-cache.yml` runs a post-warm `prune-stale-oci-tags` job on `schedule` / `workflow_dispatch` that deletes untagged and `kache-v1-*`/`kache-v2-*` package versions older than 30 days.
- **Override repository:** Set repository variable `KACHE_OCI_REPOSITORY` (CI) or pass `nv cache setup --oci-repository <repo>` / `NV_CACHE_OCI_REPOSITORY` (local) to point at a different OCI registry package.

```bash
# Enable public read-only GHCR OCI cache globally for plain `cargo` commands (no flags needed):
nv cache setup
nv cache status          # checks kache, RUSTC_WRAPPER, toolchain parity, OCI/S3 mode, empty KACHE_OCI_* vars, rustflags
nv doctor                # includes toolchain parity, remote cache status, and ~/.cargo/config.toml rustflags lint

# External apps: `nv new app` / `nv init` emit pinned `rust-toolchain.toml` (with `wasm32-unknown-unknown`)
# and `nv dev` / `nv build` use `ghcr.io/nativeview/kache-cache` automatically (pass `--no-cache` to omit cache notes/config):
nv new app my-app
```

### Optional Self-Hosted Override: Cloudflare R2 / S3 + Worker Edge CDN

Setting `KACHE_S3_BUCKET` (in CI) or passing `--endpoint` + `--bucket` (in `nv cache setup`) switches `setup-kache`, `warm-cache.yml`, and `nv cache` to an S3-compatible bucket (such as Cloudflare R2) with an optional read-only Cloudflare Worker Edge CDN (`packages/tools/cache-cdn`).

1. **R2 bucket & lifecycle TTL:** Create an R2 bucket (e.g. `nativeview-cargo-cache`, prefix `nativeview/v1`) and attach an Object Lifecycle rule expiring objects after 30–60 days.
2. **Public read-only Cloudflare Worker Edge CDN (`packages/tools/cache-cdn`):** `kache 2.5.0` signs S3 requests with AWS SigV4. Deploying the read-only Edge CDN Worker in front of R2 accepts dummy client credentials (`AWS_ACCESS_KEY_ID=public` / `AWS_SECRET_ACCESS_KEY=public`), strips SigV4 headers when computing Cloudflare Cache API keys (`caches.default`), enforces read-only (`PUT`/`POST`/`DELETE`/`PATCH` -> `403 AccessDenied`), and serves `/sdk/<path>` release tarballs on the same domain:
   1. Copy the template config (`wrangler.toml` is gitignored):
      ```bash
      cd packages/tools/cache-cdn && cp wrangler.toml.example wrangler.toml
      ```
   2. Edit `wrangler.toml` with your own `BUCKET_NAME`, `[[r2_buckets]]` binding, and a custom domain route (`routes = [{ pattern = "cache.example.com", custom_domain = true }]`; Cloudflare Cache API writes require a custom domain rather than `workers.dev`).
   3. Deploy with Wrangler:
      ```bash
      npx wrangler deploy
      ```
3. **Scoped R2 API tokens:**
   - One **Object Read & Write** R2 API token (`KACHE_S3_ACCESS_KEY_ID` / `KACHE_S3_SECRET_ACCESS_KEY`) pointed at the direct R2 S3 API (`KACHE_S3_ENDPOINT`) for `main` pushes, release tags, and `warm-cache.yml`.
   - *(Optional)* One **Object Read Only** R2 API token (`KACHE_S3_RO_ACCESS_KEY_ID` / `KACHE_S3_RO_SECRET_ACCESS_KEY`) for authenticated direct-R2 PR reads; when omitted (including on fork PRs), `setup-kache` falls back to zero-secret `KACHE_PUBLIC_ENDPOINT`.

| Kind | Name | Purpose |
| :--- | :--- | :--- |
| Variable | `KACHE_OCI_REPOSITORY` | Optional OCI override (defaults to `ghcr.io/nativeview/kache-cache` when `KACHE_S3_BUCKET` is empty) |
| Variable | `KACHE_S3_BUCKET` | Optional S3/R2 bucket name; when set, selects S3/R2 mode over OCI |
| Variable | `KACHE_S3_ENDPOINT` | Direct R2 S3 API endpoint URL (`https://<account>.r2.cloudflarestorage.com`, required for S3 writes) |
| Variable | `KACHE_PUBLIC_ENDPOINT` | Public read-only Edge CDN Worker URL (`https://cache.example.com`) for zero-secret S3 PR reads |
| Variable | `KACHE_S3_REGION` | Region (`auto` for Cloudflare R2) |
| Secret | `KACHE_S3_ACCESS_KEY_ID` / `KACHE_S3_SECRET_ACCESS_KEY` | Read & Write R2 API token (`main`, tags, `warm-cache.yml`; never uses `KACHE_PUBLIC_ENDPOINT`) |
| Secret | `KACHE_S3_RO_ACCESS_KEY_ID` / `KACHE_S3_RO_SECRET_ACCESS_KEY` | Optional Read-Only R2 API token for direct-R2 PR reads |

```bash
# Public read-only S3/Worker Edge CDN setup (zero R2 credentials required):
nv cache setup --public --endpoint "$NV_CACHE_PUBLIC_ENDPOINT" --bucket "$NV_CACHE_BUCKET"
nv cache pull --public   # injects dummy `public`/`public` creds automatically (or export NV_CACHE_PUBLIC=1)

# Authenticated direct R2 setup:
nv cache setup --endpoint "$NV_CACHE_ENDPOINT" --bucket "$NV_CACHE_BUCKET"
nv cache pull            # runs `kache sync --pull --workspace --allow-partial` (add `--all` for full bucket)

# Serve prebuilt native SDK bundles (`nativeview-sdk-<tag>.tar.gz`) from the same Worker domain:
NV_SDK_CDN_URL="https://cache.example.com/sdk" nv sdk install
```

## Finishing & verification

`AGENTS.md` (*Workflow*) says how work gets onto `main`: plain git, no landing tool. Before the merge, run only the tests of what you changed, once. The full suite runs on GitHub for pull requests and release tags (`ci.yml`); at night only benchmarks, the docs site, and the placement tables. **Nothing tests `main` as a whole after a merge**: a red there is found by whoever meets it, and is fixed forward.

This table says which suite covers which paths. Pick the smallest one that can fail because of your change; `check-all.sh --only <id>` runs a single suite.

| Changed paths | Covered by |
| :--- | :--- |
| Rust sources / manifests | `cargo nextest run -p <crate>` for the crates you changed. `scripts/test-affected.sh --files {files}` adds what depends on them through normal / build edges (dev-dependents: their tests only) and the packages reading the files (`nv-repo affected`). When that is more than 24 packages, it tests only the owners and says so; `--all` tests everything |
| `Cargo.lock`, any `Cargo.toml` | + `scripts/cargo-affected.sh … -- check` and `-- clippy` over the same selection. `nv-repo affected` compares the Cargo files with the merge base with `main` (or `--base`): changed lock packages and what reaches them; a member manifest changed only in `dev-dependencies` / test targets selects that member alone; a root `[patch]` / `[profile]` / `workspace.lints` / `workspace.package` change, or no known base, selects every package |
| `packages/core/**` Rust | + `cargo check --workspace --all-targets` (dependents still compile) |
| any source tree (`packages`, `hosts`, `examples`, `cxx`, `lints`, `scripts`, …) | arch invariants via nextest (minus the scaffold roundtrip) |
| `packages/core/{abi,codegen,tables}`, `spec.rs`, xtask | `cargo xtask codegen abi` + `--check`, `cargo xtask codegen specs` + `--check`, host-cxx / host-ts runtimes (`abi`: release clamp + 32-bit layouts) |
| scaffold / arch-invariants / codegen | `check-all.sh --only scaffold` |
| lint rules / any lintable source | `ast-grep test` + `scan` / `ast-grep scan {files}` |
| `packages/core/host-*`, codegen templates | that host runtime (`--only host-ts`, …) |
| a module's `spec.rs`, `build.rs`, `examples/**`, `{cxx,apple,android,dart,js,ts,web}/**` | `scripts/module-sdk-tests.sh --files {files}`: the clients of all languages, against the real engine for Rust modules |
| native test programs, `packages/modules/*/cxx/**`, `cxx/**` | `check-all.sh --only native-modules` (every module CTest), `os-modules` for `cxx/os-modules` and `cxx/cmake` |
| `packages/core/host-java/jni/**`, `packages/modules/*/android/jni/**` | `check-all.sh --only android-jni` |
| `packages/modules/*/web/js/**`, TypeScript generator, `hybrid-web`, `hybrid-macros` | `cargo test -p nativeview-codegen --test web_host_js_typecheck --test hybrid_web_host_glue` |
| `packages/backends/web/src/**`, `packages/modules/*/web/**` | + `node packages/tools/web-dom-bench/run.mjs --check` |
| `packages/framework/**`, `packages/core/hash/**` | + `check-all.sh --only features,wasip2` |
| `hosts/{web-kit,rn-kit,nitro-ui-kit}/**` | `check-all.sh --only host-kits`; web-kit: `node hosts/web-kit/e2e/run.mjs` |
| `packages/tools/rustc-codegen-js/**` | `check-all.sh --only codegen-js` |
| `packages/backends/web/js/soft_nav.js` | `node --test packages/backends/web/js/soft_nav.test.mjs` (Chrome, 8 s) |
| `packages/tools/cache-cdn/**` | `node --test packages/tools/cache-cdn/test/*.test.mjs` |
| `**/benches/**`, `benchmarks/**` | `check-all.sh --only bench` |
| platform leaves (`*/apple`, `*/windows`, `hosts/qt-shell`, `packages/backends/compose`, …) | that platform suite (`--only swiftui,macos,ios`, `windows`, `qt`, `gtk`, `android`, `flutter`, `skia`, `tui`, `wasm`, `web-e2e`) |
| `*.sh`, `scripts/**`, `.github/**` | `bash -n {files}`, the `nativeview-repo-tools` script tests |
| `docs/content/**` | `cargo xtask docs-site check`; other docs: nothing |
| `.cargo/**`, `rust-toolchain.toml`, `clippy.toml`  | workspace Clippy; `Cargo.lock` / `deny.toml`: `cargo deny check`; `Cargo.lock` / `Cargo.toml`: `cargo hakari generate --diff` |

A suite gaining an input outside these paths needs a new entry here.

### The full suite (`scripts/check-all.sh`)

`./scripts/check-all.sh` runs every suite the machine has a toolchain for (30+ min); `--only <id,…>` runs a subset (ids: `SUITE_IDS` in `scripts/check-select.sh`; an unknown id exits 2 before anything builds). ABI codegen always runs first: later suites read its gitignored outputs. `NV_HOST_RUNTIMES_OPTIONAL=1` skips a host runtime whose toolchain is missing instead of failing it.

- **Background lane:** suites that never build with cargo (ast-grep, cargo-deny, hakari, host-ts) run concurrently with the cargo lane; cargo stages stay sequential (they serialize on the target-dir lock, and one build at a time bounds memory).
- **Persistent build dirs:** CMake / SwiftPM outputs live in `target/nv-check-build/` (Ninja + ccache); a second run in the same worktree builds in a temp dir (an `flock` on fd 9 of `target/nv-check-build.flock` via `nv-repo lock-fd`, which the kernel drops however the run ends). INT / TERM stop the running suite's whole process tree (cargo, rustc, ninja).
- **Load-aware jobs:** `CARGO_BUILD_JOBS`, `CMAKE_BUILD_PARALLEL_LEVEL` and `NEXTEST_TEST_THREADS` default to the CPUs the 1-minute load average leaves idle, at least half of them. `CCACHE_BASEDIR` / `CCACHE_NOHASHDIR` make ccache hit across worktrees.
- **Fewer cargo invocations:** even a no-op `cargo` call fingerprints the whole graph (~20 s at load 160), so stages build once and run binaries directly (codegen builds xtask once, then runs generate and `--check`).
- **Timing:** every suite records its wall time in the summary table; the totals line prints the run's wall time.

## Canonical Build, Test & Benchmark Commands

```bash
# Rust workspace tests, Clippy gate, core ABI & per-crate spec binding drift checks, and benchmarks
cargo nextest run --locked --workspace
cargo test --locked --workspace --doc
cargo clippy --workspace --all-targets -- -D warnings
cargo run --locked -p nativeview-xtask -- codegen abi --check
cargo run --locked -p nativeview-xtask -- codegen specs --check

# Per-crate spec binding regeneration (runs `nativeview_codegen::build::emit_spec_bindings()` in build.rs;
# emits Swift/Kotlin/Dart/C++/TS bindings into present leaves and `<target>/nv-docs-api/generated/<crate>.json`;
# set `NV_CODEGEN_CHECK=1` to fail a build on binding drift in CI):
cargo build --locked -p nativeview-clipboard
scripts/module-sdk-tests.sh clipboard system-env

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
node hosts/web-shell/e2e/run.mjs --no-screenshot
# Web live DOM sync: edge cases + benchmark (commit ms, JS<->wasm string crossings, JS calls per frame)
node packages/tools/web-dom-bench/run.mjs --check        # edge cases + 1 verified frame per scenario (dev profile)
node packages/tools/web-dom-bench/run.mjs                # 1k / 10k rows, `wasm-bench` profile; --out <json>
```

## CMake binding generation

On a source checkout, `nv_ensure_abi_codegen()` invokes `nativeview-abi-codegen --with-specs` when its inputs change or a required header is missing. The command runs both generators before CMake updates the build tree's stamp. The standalone generator still defaults to ABI files alone. Keep each worktree's own Cargo target and CMake build directory.

To check the two passes independently of a shell build, run these from the checkout root after generating the bindings.

```sh
NV_CODEGEN_CHECK=1 heavy -- cargo run --locked -p nativeview-abi-codegen -- --with-specs --check
heavy -- cmake -S packages/modules/button/cxx -B build/button-check -G Ninja -DNV_CODEGEN_CHECK=ON &&
  heavy -- cmake --build build/button-check --target nv_codegen_abi
```

In check mode, both configure and the explicit target must fail on drift without repairing the file or advancing the stamp. For a warm comparison, run the same configure command after each generator has built once. Separate time in the queue from process elapsed time, and compare the build graphs with `cargo tree --locked -e normal,build -p <package>`.

## Native Windows loop (MSVC, Direct2D shell, Skia, Edge)

Tested on Windows 11 with Visual Studio 18 Community (MSVC 14.51, its bundled CMake and Ninja), Windows SDK 10.0.26100, Rust 1.100 and Edge. Run the C++ steps from a shell that has called `vcvars64.bat` (`"C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"`); serialize MSVC Ninja builds (see `docs/UPSTREAM.md`, `C1090`).

In a Visual Studio developer command prompt, chain each step so a failed compile or link cannot run a stale executable. If `vcvars64.bat` cannot find `vswhere.exe`, prepend `%ProgramFiles(x86)%\Microsoft Visual Studio\Installer` to this prompt's `PATH` before calling it.

```bat
heavy --only msvc -- cmake -S hosts/windows-shell -B build/windows-shell -G Ninja -DCMAKE_BUILD_TYPE=Debug && ^
heavy --only msvc -- cmake --build build/windows-shell --target nv_windows_shell_test nv_windows_hot_reload_test && ^
heavy -- ctest --test-dir build/windows-shell -R "^windows_(shell_test|shell_selection|hot_reload_test)$" --no-tests=error --output-on-failure

heavy -- build\windows-shell\nv_windows_shell_test.exe --list
heavy -- build\windows-shell\nv_windows_shell_test.exe --only direct2d_corners
```

`--only` takes one exact suite name. With no arguments the runner calls all suites in order. Selecting `live_kitchen_sink` or `content_transition` requires `NV_TEST_KITCHEN_SINK_DYLIB`. The selection test passes a non-library file as the guest and checks that the load assertion reaches stderr and the process exits. To check for a leftover lock, run it before relinking the same target. Close only windows and processes you started.

To measure the MSVC precompiled header, start a fresh Ninja Debug build with `-DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON` and build `nv_windows_shell_test` to warm the dependencies. Reconfigure with the switch `OFF`, rebuild that target, then repeat with the switch `ON`. Compare the two rebuilds. Check that Ninja compiled the same test sources and linked the executable both times. Include header creation in the first measurement and record peak committed memory alongside CPU and elapsed time. Leave the switch `OFF` for normal use.

Before desktop automation, run `qwinsta.exe` and check the row marked `>`. A disconnected session cannot establish interactive coverage. Record that limitation and use offscreen suites such as `direct2d_corners` for pixels. Reconnect and unlock the session for pointer, focus and UI Automation checks.

```bash
# Kitchen sink in the Direct2D shell, live or captured to a BMP at scale 2
heavy --only msvc -- cmake --build build/windows-shell --target nv_windows_shell &&
heavy -- cargo build -p nativeview-example-kitchen-sink &&
build/windows-shell/nv_windows_shell.exe --dylib target/debug/nativeview_example_kitchen_sink.dll
heavy -- build/windows-shell/nv_windows_shell.exe --dylib target/debug/nativeview_example_kitchen_sink.dll \
  --prop demo=motion --screenshot out.bmp --scale 2

# Same app in the Skia desktop shell
cargo run -p nativeview-skia-shell -- target/debug/nativeview_example_kitchen_sink.dll --no-ws

# Web build + browser e2e in Edge (no Chrome needed); `rustup target add wasm32-unknown-unknown` first
heavy -- bash hosts/web-shell/build.sh --dev kitchen-sink &&
NV_CHROME_BIN="C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe" \
  NV_E2E_ONLY=close-requests heavy -- node hosts/web-shell/e2e/run.mjs --dev --no-screenshot
```

- Both shell test runners call `configure_test_process()` before any `NV_CHECK` so debug CRT aborts cannot wait on a dialog.
- With "Animation effects" off in Windows settings (`SPI_GETCLIENTAREAANIMATION`), the shell reports reduced motion and transitions jump to their end value; turn it on to watch animations live.

