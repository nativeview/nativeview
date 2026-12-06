# Native View Engine (`nv`)

**Native View Engine (`nv`)** is a native-speed, multi-backend cross-platform UI engine written in Rust and C++20. Write declarative UI once in Rust (`nativeview-view` `view!` + fine-grained signals, or any custom frontend) and drive **real platform-native views**, **GPU/Skia canvases**, and **Web WASM + Semantic HTML5 SSR** from one zero-copy binary ABI — with sub-second agentic hot reload and zero JS VM overhead.

[Documentation](https://nativeview.github.io/nativeview/docs) · [Live Progress](https://nativeview.github.io/nativeview/progress) · [Live Benchmarks](https://nativeview.github.io/nativeview/benchmarks) · [Examples](https://nativeview.github.io/nativeview/examples) · [Changelog](docs/CHANGELOG.md) · [Roadmap](docs/BACKLOG.md)

> [!WARNING]
> This project is actively under construction. Everything is tracked honestly on an L0–L4 rubric in [`docs/progress.json`](docs/progress.json): **89 / 103 tracked packages are at L2 Working Core (86%)**, **14 at L1 Prototype**, **0 L0 stubs**, and **0% at L3–L4** (pending multi-OS hardware QA).

> [!NOTE]
> Contributions, issues, and feedback are very welcome — open a PR/discussion or [reach out here](https://samuelscheit.com/#contact).

---

## Live Project Progress & L0–L4 Maturity

<a href="https://nativeview.github.io/nativeview/progress">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.github.io/nativeview/assets/readme-progress-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://nativeview.github.io/nativeview/assets/readme-progress-light.svg">
    <img alt="Native View Engine live progress dashboard: L0-L4 readiness, 103-package treemap, and maturity trends" src="https://nativeview.github.io/nativeview/assets/readme-progress-light.svg" width="920">
  </picture>
</a>

---

## Live Benchmarks & Performance

Real measured medians from [`benchmarks/baseline.json`](benchmarks/baseline.json) (`cargo nv bench` on Apple M1 Ultra + C++20 `nv_host_cxx_bench --json`) and deterministic `NV02` wire sizes in [`benchmarks/history.jsonl`](benchmarks/history.jsonl):

<a href="https://nativeview.github.io/nativeview/benchmarks">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.github.io/nativeview/assets/readme-benchmarks-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://nativeview.github.io/nativeview/assets/readme-benchmarks-light.svg">
    <img alt="Native View Engine live cross-layer benchmarks, WASM Brotli budget gauge, and trend chart" src="https://nativeview.github.io/nativeview/assets/readme-benchmarks-light.svg" width="920">
  </picture>
</a>

---

## Capability Modules & Platform Matrix (All 30 Modules)

Every capability lives as an opt-in standalone crate under `packages/modules/<cap>/` with zero core/backend coupling.
Legend: **✓** Verified live · **◐** Cross-compiled / off-target verified · **—** Not applicable or planned.

### OS & Native Host Capabilities (13 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`app-scene`](packages/modules/app-scene) | L2 | Direct `0x001A` | ✓ | — | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | — |
| [`camera`](packages/modules/camera) | L2 | Direct `0x0019` | ✓ | ✓ | ✓ | ✓ | ◐ | ◐ | — | — | ✓ |
| [`clipboard`](packages/modules/clipboard) | L1 | Direct `0x0010` | ✓ | — | ✓ | ✓ | ◐ | — | ✓ | ✓ | ✓ |
| [`desktop-menu`](packages/modules/desktop-menu) | L2 | Direct `0x0017` | ✓ | — | ✓ | — | ◐ | ◐ | ✓ | ✓ | — |
| [`filesystem`](packages/modules/filesystem) | L2 | Direct `0x0011` | — | — | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | ✓ |
| [`haptics`](packages/modules/haptics) | L2 | Direct `0x0016` | ✓ | — | ✓ | ✓ | — | — | — | — | ✓ |
| [`linking`](packages/modules/linking) | L2 | Direct `0x0013` | ✓ | — | ✓ | ◐ | ◐ | ◐ | — | ✓ | ✓ |
| [`secure-store`](packages/modules/secure-store) | L2 | Direct `0x0012` | — | — | ✓ | ✓ | ◐ | ◐ | — | — | ✓ |
| [`storage`](packages/modules/storage) | L1 | Direct `0x0018` | — | — | — | — | — | — | — | — | — |
| [`system-env`](packages/modules/system-env) | L2 | Direct `0x0014` | ✓ | — | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | ✓ |
| [`tv`](packages/modules/tv) | L2 | Table / Input | ✓ | — | — | ✓ | — | — | — | — | — |
| [`video`](packages/modules/video) | L1 | Direct `0x001C` | ✓ | ✓ | ✓ | — | — | — | — | — | — |
| [`webview`](packages/modules/webview) | L1 | Direct `0x001B` | ✓ | — | ✓ | — | — | — | — | — | — |

### Rendering, UI & DevTools Primitives (13 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`accessibility`](packages/modules/accessibility) | L2 | Bridge | — | — | — | — | ◐ | — | — | — | — |
| [`blur`](packages/modules/blur) | L1 | `NvTable` | ✓ | — | ✓ | — | ◐ | — | — | — | ◐ |
| [`canvas`](packages/modules/canvas) | L1 | `NvTable` | ✓ | ✓ | — | — | — | — | — | — | — |
| [`charts`](packages/modules/charts) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | — | — | — | — | — |
| [`date-text`](packages/modules/date-text) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`gauge`](packages/modules/gauge) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`inspector`](packages/modules/inspector) | L2 | `NvTable` | ✓ | ✓ | — | — | — | — | — | — | — |
| [`layout-yoga`](packages/modules/layout-yoga) | L1 | Layout C++ | — | — | — | — | — | — | — | — | — |
| [`motion`](packages/modules/motion) | L1 | `NvTable` | ✓ | ✓ | — | — | — | — | — | — | — |
| [`progress`](packages/modules/progress) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`svg`](packages/modules/svg) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ◐ | — | — | — | — |
| [`toggle`](packages/modules/toggle) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`widgets`](packages/modules/widgets) | L2 | Direct `0x001D` | ✓ | — | ✓ | ✓ | ✓ | — | — | — | — |

### Web & Interop Extensions (4 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`island`](packages/modules/island) | L2 | `NvTable` | ✓ | — | — | — | — | — | — | — | — |
| [`nitro-bridge`](packages/modules/nitro-bridge) | L1 | C++ / JNI | — | — | — | ◐ | — | — | — | — | — |
| [`web-element`](packages/modules/web-element) | L1 | `NvTable` | ✓ | — | — | — | — | — | — | — | — |
| [`web-html`](packages/modules/web-html) | L1 | `NvTable` | ✓ | — | — | — | — | — | — | — | — |

<details>
<summary><strong>What's Missing / Next Up</strong> (honest gaps from <code>docs/progress.json</code> &amp; <code>docs/BACKLOG.md</code>)</summary>

- **Zero L3–L4 packages yet**: Live Windows MSVC `/W4 /WX` + D3D12/UIA runs, native Linux Wayland/Vulkan/PipeWire QA, and physical iOS/Android camera & emulator instrumentation are still pending.
- **UI Tier 1 (18/25 done) & Tier 2 (15/22 done)**: Remaining Tier 1 partials are verified CJK/Arabic/color-emoji Skia fallback, pointer capture across window exits, VoiceOver/TalkBack bidirectional screen-reader parity, multi-monitor live DPI tests, off-thread downscale image decode, and hardware Vulkan/D3D12 context-loss resets.
- **Layout-neutral `outline` focus ring**: Focus rings currently carry a temporary border-width exemption until the cross-host `outline` style primitive lands.
- **Native `WebView` & `VideoPlayer` leaves**: Apple + Web are live; Windows (WebView2/MF), Linux (WebKitGTK/GStreamer), Android (WebView/ExoPlayer), and Flutter adapters remain open.
- **Runnable example apps per module**: `widgets/example/` (iOS WidgetKit + Android RemoteViews + Windows Adaptive Cards), `app-scene/example/`, and `camera/example/` exist; remaining modules still need colocated multi-platform example apps.
- **7 deferred pure-L0 stubs**: `audio`, `fonts`, `location`, `notifications`, `sensors`, `share`, and `web-auth` were deleted until backed by real OS APIs.

</details>

---

## Architecture at a Glance

```text
Rust App (nativeview-view view! + signals, or any NvApp frontend)
  │  Single-source #[derive(NvAbi)] & #[nativeview_hybrid_spec] (ABI v14)
  │  nv_get_interface(1..=6): Surface | Layout | Component | Dev | Host | DirectHost (6)
  │  Bit-packed NodeStore tables → NV02 wire slabs → single zero-copy NvSceneView
  ▼
packages/core/ (engine, store, tables, layout, runtime, wire, resources, host-{cxx,swift,java,dart,ts,android})
  ├──► 12 Platform Hosts (hosts/*)
  │     apple-common, macos-shell, ios-shell, swiftui-kit,
  │     windows-shell (D2D/DirectWrite), gtk-shell (GTK4), qt-shell (Qt 6),
  │     android-shell (JNI), backends/{android,compose}, backends/flutter (dart:ffi),
  │     skia-shell (CPU/Metal/Vulkan/D3D12), web-shell (WASM DOM + Option 5 SSR)
  ├──► 30 Standalone Capability Modules (packages/modules/*)
  │     Camera (0x0019), OS Widgets (0x001D), App-Scene (0x001A), Desktop Menu (0x0017),
  │     Charts (Web+Skia SVG), SVG, Gauge, Progress, Motion, TV Spatial Nav, ...
  └──► Fullstack, Sync & Tooling (packages/framework/*, packages/tools/*)
        nativeview-ui (OKLCH 4-polarity Theme), nativeview-router, nativeview-i18n, nativeview-mdx, nativeview-docs,
        nativeview-rpc / nativeview-rpc-wire / nativeview-ssr / nativeview-query / nativeview-sync (QUIC/WT/WSS CRDT + SDUI),
        nativeview-codegen (6 languages), nativeview-cli (nv dev wait, nv build, nv sdk, nv new app), nativeview-xtask (cargo xtask codegen/progress/bench)
```

---

## 30-Second Quick Start

```bash
# 1. Verify ABI codegen parity and run the cross-platform check suite (a subset: --only host-ts,arch)
cargo xtask codegen abi --check
./scripts/check-all.sh

# 2. Check honest repo progress or run Criterion + C++20 benchmarks
cargo xtask progress status
cargo bench -p nativeview-bench

# 3. Iterate on Rust UI with sub-second agentic hot reload (Skia, Web, or iOS Sim)
cargo nv dev --package nativeview-studio-workspace --pair --auto-ports --skia
cargo nv dev wait examples/studio-workspace/src/lib.rs --require-host --json

# 4. Build the static SSR docs + live /progress & /benchmarks dashboards locally
cargo run --locked -p nativeview-docs-site --bin nativeview-docs-site -- build --out dist/docs --skip-wasm
```

---

## Documentation, Progress & Roadmap

- [Live Progress Dashboard](https://nativeview.github.io/nativeview/progress) · Machine-readable SSoT: [`docs/progress.json`](docs/progress.json) & [`docs/progress-history.jsonl`](docs/progress-history.jsonl)
- [Live Benchmarks Dashboard](https://nativeview.github.io/nativeview/benchmarks) · Baselines: [`benchmarks/baseline.json`](benchmarks/baseline.json) & [`benchmarks/history.jsonl`](benchmarks/history.jsonl)
- [Architecture & Multi-Backend Design](docs/architecture.md)
- [Iteration Speed & Hot-Reload Playbook](docs/iteration-speed.md)
- [Open Prioritized Backlog](docs/BACKLOG.md) & [Shipped Changelog](docs/CHANGELOG.md)
- [Engineering Invariants (`AGENTS.md`)](AGENTS.md)
