# AGENTS.md — `native-view-engine`

Keep this file lean. Detailed specs, ADRs, and `[INV:<id>]` definitions live in `docs/architecture.md`.

## Docs

- [docs/architecture.md](docs/architecture.md) — Layers, ADRs, and full `[INV:<id>]` mechanical invariant registry.
- [docs/BACKLOG.md](docs/BACKLOG.md) — Open roadmap (keep open-only).
- [docs/CHANGELOG.md](docs/CHANGELOG.md) — Shipped milestones.
- [docs/progress.json](docs/progress.json) — L0–L4 maturity SSOT (`cargo xtask progress status|set|snapshot|check`).
- [docs/UPSTREAM.md](docs/UPSTREAM.md) — Known upstream/toolchain/OS bugs and mitigations.
- [docs/iteration-speed.md](docs/iteration-speed.md) — UI hot-reload loop (`nv dev wait`), builds, tests, and benchmarks.
- [docs/design/backend-slimming.md](docs/design/backend-slimming.md) — Backend/host placement rules and extension points.
- [docs/delegate-brief.md](docs/delegate-brief.md) — Required lines for implementation delegate briefs.

## Core Invariants

- **Single IR & generated C ABI**: The repository has zero Dioxus [INV:zero-dioxus]; UI is `nativeview-view` (`view!`). Cross-language boundaries use one flat `NvSceneView` / `SceneReader` (no C++ bridge). Single-source all cross-language C ABI / FFI specs in `packages/core/abi` (`#[derive(NvAbi)]`) or `packages/modules/*/src/spec.rs` (`#[nativeview_hybrid_spec]`) and shared policies in `nv_policy!`. Before writing any FFI mirror, codec, constant table, or test helper, check and extend `nativeview-abi`, `nativeview-codegen`, `nativeview-codec`, and `nativeview-test-support`.
- **Never commit generated or build artifacts**: Generated files use `*.generated.*` (Java: `io.github.nativeview.host.generated`), stay gitignored, and regenerate via `cargo xtask codegen abi` (`--check` for parity). Never commit traces, screenshots, or golden diffs (refs `<= 16 KiB` in `<crate>/tests/goldens/`, blessed locally via `NV_UPDATE_GOLDENS=1`).
- **Data-oriented & clean**: In-process paths read direct typed `NodeStore` word tables (zero per-node heap fields, zero runtime `serde_json`, zero legacy shims/backwards compat). Use `const fn xxh64` (zero FNV-1a [INV:zero-fnv1a]), typed `#[repr(transparent)]` handles, `< 650` lines/file, `<= 16` `.rs` files/dir (group `<prefix>_*.rs` into `<prefix>/`), file names that never repeat their path (`camera/linux/capture.c` / `Host.hpp`, not `nv_camera_linux_capture.c` / `NvLinuxCameraHost.hpp`; Swift names unique per target [INV:no-stutter-names]), repo headers included only as `nv/<module>/<platform>/…` from `include/` dirs or relative within their module [INV:namespaced-includes], and drop Skia surfaces/`DirectContext` before native GPU devices/windows.
- **Modules & placement**: One standalone crate per capability under `packages/modules/<cap>/` (scaffold with `cargo xtask new module <cap>`); single-source OS cores (`apple/`, `windows/`, `linux/`, `android/`, `web/`), zero GTK3/`muda`/`tray-icon`. Core and backends never depend on modules; `hosts/` holds no library code. Backends hold only rendering/glue listed in `BACKEND_SUBMODULES`; new capability logic goes in a module leaf behind a core extension point (≥ 2 consumers), and shared host policy travels via `SceneFacts` (`cargo xtask new scene-fact`), Direct-FFI, or generated constants. Placement tables only shrink vs `origin/main` (growth requires a `Placement-Growth: <TABLE> <key>: <reason>` trailer).
- **Platform-native first, all-platforms parity & dogfood**: Prefer OS/browser APIs first; express UI interaction states via `TypedStyle` state rules. Whenever adding or extending any capability, interaction, or rendering feature, implement it across **every** supported platform leaf for that module (Web, Skia, C++/GTK/Qt/Windows, Apple/SwiftUI, Android/Compose, Dart/Flutter — never leave platforms behind). Fix missing engine primitives when dogfooding exposes them instead of patching app code.

## Workflow

- **Design & verification**: Question premises and audit live code + existing generators before designing. Run multi-pass fresh-eyes adversarial review (`gemini-4-neon`) across perf, soundness, ergonomics, verification honesty, placement, and anti-reinvention. Enforce invariants mechanically in `packages/tools/arch-invariants` (tag `[INV:<id>]` in `docs/architecture.md` / `docs/BACKLOG.md`), guard 0-alloc hot paths with `nativeview_test_support::CountingAlloc`, and ship latency + allocation benchmarks for perf work. Never silence or work around invariant/lint failures — fix the root cause.
- **Delegation & landing**: Delegate via T3 `delegate_task` with the lines from [docs/delegate-brief.md](docs/delegate-brief.md) (`isolation: "shared"` for one editor, `"worktree"` for parallel editors — delete promptly after landing; `samuel-pc` for Windows). Never restrict delegate paths — every delegate owns the full repo and fixes shared foundations when needed. Keep `docs/BACKLOG.md`, `docs/progress.json`, and `docs/CHANGELOG.md` updated.
- **Landing** (user, 06.12.2026: no pre-merge gate; land immediately, even when tests fail, then fix forward): commit, `land` at once in small slices, run `test_changed` (only the checks your change affects, rules in `.pi/land.json`) and land fixes for your failures as follow-up commits. Never hold finished work for green checks or other agents' changes. `land` it rebases onto `origin/main` and pushes in seconds (no `integration` branch, never a manual push). Without the harness's tools: `node ~/.pi/agent/harness/current/extensions/land/cli.ts test-changed|land`. Never run `scripts/check-all.sh` or the workspace suite yourself and never wait for verification: the land verifier tests `main` after every landing (and the full gate nightly/idle) and sends a red to the thread that landed it. Fix red forward with a new commit, never revert.

## Verification

`test_changed` runs what your change affects (`scripts/test-affected.sh --files …`: owners, dependents and readers through nextest; arch invariants, ast-grep, ABI parity, platform suites via `scripts/check-all.sh --only <id>`, script tests by path). `scripts/check-all.sh` (the full gate) belongs to the land verifier on `main`.

For fast UI hot-reload (`cargo nv dev` / `nv dev wait`), see [docs/iteration-speed.md](docs/iteration-speed.md).
