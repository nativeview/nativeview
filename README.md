<p align="center">
  <a href="https://nativeview.org">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/logo.svg">
      <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/favicon.svg">
      <img src="https://nativeview.org/assets/docs/favicon.svg" alt="Native View Engine" width="64" height="64">
    </picture>
  </a>
</p>

<h1 align="center">Native View Engine (<code>nv</code>)</h1>

<p align="center">
  <strong>Write declarative UI once in Rust. Render real platform-native views, Skia GPU canvases, Terminal TUIs, and Web WASM + Streaming SSR from one zero-copy binary ABI.</strong>
</p>

<p align="center">
  <a href="https://crates.io/crates/nativeview"><img src="https://img.shields.io/crates/v/nativeview.svg" alt="crates.io"></a>
  <a href="https://docs.rs/nativeview"><img src="https://docs.rs/nativeview/badge.svg" alt="docs.rs"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <a href="https://nativeview.org/docs"><img src="https://img.shields.io/badge/docs-nativeview.org-4672FF.svg" alt="Documentation"></a>
  <a href="https://nativeview.org/examples"><img src="https://img.shields.io/badge/live_demos-interactive-059669.svg" alt="Live Demos"></a>
</p>

<p align="center">
  <a href="https://nativeview.org/docs">Documentation</a> ·
  <a href="https://docs.rs/nativeview">API Reference</a> ·
  <a href="https://nativeview.org/examples">Live Examples</a> ·
  <a href="https://nativeview.org/progress">Progress</a> ·
  <a href="https://nativeview.org/benchmarks">Benchmarks</a> ·
  <a href="docs/BACKLOG.md">Roadmap</a>
</p>

<p align="center">
  <a href="https://nativeview.org">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/hero-dark.svg">
      <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/hero-light.svg">
      <img alt="Native View Engine: one Rust view! component rendered across Skia GPU desktop, native iOS/Android views, and Web WASM + SSR" src="https://nativeview.org/assets/docs/hero-dark.svg" width="920">
    </picture>
  </a>
</p>

> [!NOTE]
> **Active construction, tracked honestly:** every package is graded L0–L4 in [`docs/progress.json`](docs/progress.json) (currently **2 L4 Gold Standard**, **84 L3 Production-Grade**, **45 L2 Working Core**, **6 L1 Prototype**, and **0 L0 stubs** across 137 tracked packages — live dashboard below). Contributions, issues, and feedback are very welcome — open a PR/discussion or [reach out here](https://samuelscheit.com/#contact).

---

## Write UI Once in Rust

`nativeview` pairs a zero-VDOM `view!` macro and fine-grained push-pull signals with an OKLCH accessible UI kit — writing straight into a cache-line-aligned `NodeStore` with zero JS VM overhead:

```rust
use nativeview::prelude::*;

#[component]
fn CounterCard() -> impl View {
    let count = Signal::new(0i32);

    view! {
        ThemeProvider {
            Card(nv_style: TypedStyle::new().padding(20.0).gap(12.0).radius(12.0)) {
                Text("Native View Engine")
                Text(move || format!("Count: {}", count.get()))
                Node(style: TypedStyle::new().flex_row().gap(8.0)) {
                    Button(
                        variant: ButtonVariant::Primary,
                        on_press: move |()| count.set(count.get() + 1),
                    ) {
                        Text("Increment")
                    }
                    Button(
                        variant: ButtonVariant::Outline,
                        on_press: move |()| count.set(0),
                    ) {
                        Text("Reset")
                    }
                }
            }
        }
    }
}
```

---

## Quick Start

Add the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate to your project (default features enable `core`, `ui`, `router`, and `web-dom`). Pin the exact pre-1.0 release version (`=0.1.0`) so Cargo resolves a matching release cohort (for prereleases, Cargo excludes prerelease versions from `"0.1"` ranges):

```toml
[dependencies]
nativeview = { version = "=0.1.0", features = ["desktop"] } # or "tui", "web", "ssr", "fullstack", "headless"
```

To build directly against `main` before a crates.io release is cut, point Cargo at this repository (`nativeview = { git = "https://github.com/nativeview/nativeview", features = ["desktop"] }`).

Or scaffold and hot-reload a multi-platform app with the `nv` CLI (`nativeview-cli`):

```bash
# Install the CLI
cargo install nativeview-cli

# Create a new app and run with sub-second hot reload
nv new app my-app && cd my-app
nv dev --skia          # Desktop GPU window (Metal / Vulkan / D3D12)
nv dev -t tui          # Terminal TUI (cell grid + Kitty/iTerm2/Sixel/Unicode graphics)
nv dev --web           # Browser WASM DOM + Semantic HTML5 SSR
```

Browse runnable workspace examples right in the repo:

- [`packages/nativeview/examples/`](packages/nativeview/examples/) — bite-sized counter, styled card, headless testing, CBOR RPC, and CRDT multiplayer examples (`cargo run -p nativeview --example 01_counter_headless --features headless`)
- [`examples/studio-workspace`](examples/studio-workspace) — local-first workspace example with multiplayer cursors, 100k-row virtual list, and docs editor ([Try live](https://nativeview.org/examples/studio/))
- [`examples/kitchen-sink`](examples/kitchen-sink) — interactive gallery of every `nativeview-ui` primitive, theme polarity, RTL locale, and TV spatial focus ([Try live](https://nativeview.org/examples/kitchen-sink/))
- [`examples/fullstack-issues`](examples/fullstack-issues) — end-to-end typed CBOR RPC, streaming Declarative Shadow DOM SSR, optimistic `QueryClient`, and WASI-P2 edge server

---

## Why NativeView

- **One IR, Every Renderer:** The same `NodeStore` drives **real native OS views** (AppKit, UIKit/SwiftUI, Android Views/Compose, GTK4, Qt 6, Win32/D2D, Flutter, React Native Fabric), **Skia GPU** (Metal, Vulkan, D3D12, CPU), **Terminal TUI** (cell grid + Kitty/iTerm2/Sixel/Unicode graphics), **Web WASM DOM + Streaming SSR**, and a **Headless** test backend.
- **Zero VDOM, Fine-Grained Push-Pull Reactivity:** `Signal<T: FlatState>` stores UI state in a flat checksummed slab (verbatim hot-reload state preservation + 3-way merge); `Memo<T>` and `view!` update individual `NodeStore` words directly with zero steady-state allocations.
- **Fullstack Rust Batteries Included:** OKLCH 4-polarity `nativeview-ui` design system, typed `nativeview-router`, integer-keyed CBOR `nativeview-rpc`, flat-SoA `nativeview-query`, zero-inline-JS streaming `nativeview-ssr`, and QUIC/WebTransport/WSS `nativeview-sync` CRDT rooms.
- **Single-Source 6-Language ABI:** `#[derive(NvAbi)]`, `#[derive(NvTable)]`, and `#[nativeview_hybrid_spec]` generate zero-copy C++20, Swift 6, Java/Kotlin, Dart, and TypeScript bindings with zero hand-written FFI mirrors.

---

## Architecture at a Glance

<p align="center">
  <a href="docs/architecture.md">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
      <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
      <img alt="Native View Engine 4-layer architecture: view! and signals, NodeStore and NvSceneView ABI, rendering backends and native hosts, and opt-in capability modules" src="https://nativeview.org/assets/docs/arch-overview-dark.svg" width="920">
    </picture>
  </a>
</p>

### Crate Ecosystem (`crates.io` & `docs.rs`)

Most applications start with [`nativeview`](https://docs.rs/nativeview) and enable Cargo features as needed. Every sub-crate is also published independently with full `docs.rs` documentation:

| Area | Key Crates | Purpose |
| :--- | :--- | :--- |
| **Umbrella & CLI** | [`nativeview`](https://docs.rs/nativeview), [`nativeview-cli`](https://docs.rs/nativeview-cli) | Feature-gated facade crate + `nv` dev/build/scaffold CLI |
| **View & Reactivity** | [`nativeview-view`](https://docs.rs/nativeview-view), [`nativeview-reactive`](https://docs.rs/nativeview-reactive), [`nativeview-style`](https://docs.rs/nativeview-style), [`nativeview-app`](https://docs.rs/nativeview-app) | Zero-VDOM `view!`, push-pull signals, `TypedStyle`, multi-surface runtime |
| **Core IR & ABI** | [`nativeview-store`](https://docs.rs/nativeview-store), [`nativeview-tables`](https://docs.rs/nativeview-tables), [`nativeview-layout`](https://docs.rs/nativeview-layout), [`nativeview-abi`](https://docs.rs/nativeview-abi), [`nativeview-engine`](https://docs.rs/nativeview-engine) | Word-table `NodeStore`, `NV02` wire, Taffy layout, `NvSceneView` C ABI |
| **UI Kit & Routing** | [`nativeview-ui`](https://docs.rs/nativeview-ui), [`nativeview-router`](https://docs.rs/nativeview-router), [`nativeview-i18n`](https://docs.rs/nativeview-i18n), [`nativeview-docs`](https://docs.rs/nativeview-docs) | OKLCH theme, 40+ accessible primitives, virtual list, nested router, i18n |
| **Fullstack & Sync** | [`nativeview-rpc`](https://docs.rs/nativeview-rpc), [`nativeview-server`](https://docs.rs/nativeview-server), [`nativeview-query`](https://docs.rs/nativeview-query), [`nativeview-ssr`](https://docs.rs/nativeview-ssr), [`nativeview-sync`](https://docs.rs/nativeview-sync) | CBOR RPC, Hyper/Fetch/WASI-P2 transports, streaming DSD SSR, CRDT rooms |
| **Backends** | [`nativeview-backend-skia`](https://docs.rs/nativeview-backend-skia), [`nativeview-backend-tui`](https://docs.rs/nativeview-backend-tui), [`nativeview-backend-web`](https://docs.rs/nativeview-backend-web), [`nativeview-backend-headless`](https://docs.rs/nativeview-backend-headless) | GPU/CPU Skia, Terminal TUI, WASM DOM + SSR, headless layout & semantics testing |
| **Modules** | [`nativeview-charts`](https://docs.rs/nativeview-charts), [`nativeview-svg`](https://docs.rs/nativeview-svg), [`nativeview-motion`](https://docs.rs/nativeview-motion), [`nativeview-gauge`](https://docs.rs/nativeview-gauge), [`nativeview-tv`](https://docs.rs/nativeview-tv), … | Standalone opt-in UI & OS capability modules with zero core coupling |

---

## Live Project Progress & Benchmarks

<a href="https://nativeview.org/progress">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/readme-progress-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/readme-progress-light.svg">
    <img alt="Native View Engine live progress dashboard: L0-L4 readiness, tracked package treemap, and maturity trends" src="https://nativeview.org/assets/readme-progress-light.svg" width="920">
  </picture>
</a>

<a href="https://nativeview.org/benchmarks">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/readme-benchmarks-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/readme-benchmarks-light.svg">
    <img alt="Native View Engine live cross-layer benchmarks, WASM Brotli budget gauge, and trend chart" src="https://nativeview.org/assets/readme-benchmarks-light.svg" width="920">
  </picture>
</a>

---

<details>
<summary><strong>Capability Modules &amp; Platform Matrix (29 Highlighted of 53 Modules in <code>docs/progress.json</code>)</strong></summary>

Every capability lives as an opt-in standalone crate under `packages/modules/<cap>/` with zero core/backend coupling (full 53-module breakdown in [`docs/progress.json`](docs/progress.json)).
Legend: **✓** Verified live · **◐** Cross-compiled / off-target verified · **—** Not applicable or planned.

### OS & Native Host Capabilities (13 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | TUI | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`app-scene`](packages/modules/app-scene) | L2 | Direct `0x001A` | ✓ | — | — | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | — |
| [`camera`](packages/modules/camera) | L2 | Direct `0x0019` | ✓ | ✓ | ✓ | ✓ | ✓ | ◐ | ◐ | — | — | ✓ |
| [`clipboard`](packages/modules/clipboard) | L2 | Direct `0x0010` | ✓ | — | ✓ | ✓ | ✓ | ◐ | — | ✓ | ✓ | ✓ |
| [`desktop-menu`](packages/modules/desktop-menu) | L2 | Direct `0x0017` | ✓ | — | — | ✓ | — | ◐ | ◐ | ✓ | ✓ | — |
| [`filesystem`](packages/modules/filesystem) | L2 | Direct `0x0011` | — | — | — | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | ✓ |
| [`haptics`](packages/modules/haptics) | L3 | Direct `0x0016` | ✓ | — | — | ✓ | ✓ | — | — | — | — | ✓ |
| [`linking`](packages/modules/linking) | L2 | Direct `0x0013` | ✓ | — | — | ✓ | ◐ | ◐ | ◐ | — | ✓ | ✓ |
| [`secure-store`](packages/modules/secure-store) | L2 | Direct `0x0012` | — | — | — | ✓ | ✓ | ◐ | ◐ | — | — | ✓ |
| [`storage`](packages/modules/storage) | L3 | Direct `0x0018` | ✓ | — | — | ✓ | ✓ | ◐ | ◐ | — | — | — |
| [`system-env`](packages/modules/system-env) | L2 | Direct `0x0014` | ✓ | — | ✓ | ✓ | ✓ | ◐ | ◐ | ✓ | ✓ | ✓ |
| [`tv`](packages/modules/tv) | L2 | Table / Input | ✓ | — | — | — | ✓ | — | — | — | — | — |
| [`video`](packages/modules/video) | L2 | Direct `0x001C` | ✓ | ✓ | ✓ | ✓ | ✓ | ◐ | — | ◐ | ◐ | ✓ |
| [`webview`](packages/modules/webview) | L2 | Direct `0x001B` | ✓ | — | — | ✓ | ✓ | ◐ | — | ◐ | ◐ | ✓ |

### Rendering, UI & DevTools Primitives (13 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | TUI | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`accessibility`](packages/modules/accessibility) | L2 | Bridge | — | — | — | — | — | ◐ | — | — | — | — |
| [`glass`](packages/modules/glass) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ | ✓ | ✓ |
| [`canvas`](packages/modules/canvas) | L2 | `NvTable` | ✓ | ✓ | ✓ | — | — | — | — | — | — | — |
| [`charts`](packages/modules/charts) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — | — |
| [`date-text`](packages/modules/date-text) | L3 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`gauge`](packages/modules/gauge) | L3 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`inspector`](packages/modules/inspector) | L3 | `NvTable` | ✓ | ✓ | — | — | — | — | — | — | — | — |
| [`layout-yoga`](packages/modules/layout-yoga) | L2 | Layout C++ | — | — | — | — | — | — | — | — | — | — |
| [`motion`](packages/modules/motion) | L3 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | ✓ | ✓ |
| [`progress`](packages/modules/progress) | L3 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`svg`](packages/modules/svg) | L2 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ◐ | — | — | — | — |
| [`toggle`](packages/modules/toggle) | L3 | `NvTable` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | — | — |
| [`widgets`](packages/modules/widgets) | L2 | Direct `0x001D` | ✓ | — | — | ✓ | ✓ | ✓ | — | — | — | — |

### Web & Interop Extensions (3 Modules)

| Module | Lvl | ABI / FFI | Web | Skia | TUI | Apple | Android | Win | Linux | GTK | Qt | Dart/Flut |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [`island`](packages/modules/island) | L3 | `NvTable` | ✓ | — | — | — | — | — | — | — | — | — |
| [`web-element`](packages/modules/web-element) | L3 | `NvTable` | ✓ | — | — | — | — | — | — | — | — | — |
| [`web-html`](packages/modules/web-html) | L3 | `NvTable` | ✓ | — | — | — | — | — | — | — | — | — |

</details>

<details>
<summary><strong>What's Missing / Honest Gaps</strong> (from <code>docs/progress.json</code> &amp; <code>docs/BACKLOG.md</code>)</summary>

- **2 remaining L1 prototypes**: `backends/windows` and `hosts/windows-shell` — live Windows MSVC `/W4 /WX` + D3D12/UIA runs, native Linux Wayland/Vulkan/PipeWire QA, and physical iOS/Android camera instrumentation remain open.
- **Native `WebView` & `VideoPlayer` leaves**: Apple (AppKit/UIKit/SwiftUI), Android, Flutter, Skia (`video`), and Web are live; GTK4 (WebKitGTK 6.0 / GStreamer 1.0), Qt 6 (WebEngine / Multimedia), and Windows (WebView2 / MFPlay) desktop adapters are implemented with live Linux/Windows runtime QA pending.
- **4 deferred pure-L0 stubs**: `audio`, `fonts`, `location`, and `sensors` were deleted until backed by real OS APIs.

</details>

<details>
<summary><strong>Contributing &amp; Monorepo Maintainer Commands</strong></summary>

```bash
# Verify ABI codegen parity & crate README sync
cargo xtask codegen abi --check
cargo xtask docs sync --check

# Run affected checks or the full cross-platform check suite
./scripts/check-all.sh --only host-ts,arch

# Check honest repo progress or run Criterion + C++20 benchmarks
cargo xtask progress status
cargo bench -p nativeview-bench

# Iterate on Rust UI with sub-second agentic hot reload (Skia, Web, or iOS Sim)
cargo nv dev --package nativeview-studio-workspace --pair --auto-ports --skia
cargo nv dev wait examples/studio-workspace/src/lib.rs --require-host --json

# Build the static SSR docs + live /progress, /benchmarks, and /assets/docs SVGs locally
cargo xtask docs-site build --out dist/docs --skip-wasm
```

</details>

---

## Documentation, Architecture & License

- [Architecture & Multi-Backend Design](docs/architecture.md) · [Engineering Invariants (`AGENTS.md`)](AGENTS.md)
- [Iteration Speed & Hot-Reload Playbook](docs/iteration-speed.md)
- [Open Prioritized Backlog](docs/BACKLOG.md) · [Shipped Changelog](docs/CHANGELOG.md)
- Machine-readable SSoT: [`docs/progress.json`](docs/progress.json) · [`benchmarks/baseline.json`](benchmarks/baseline.json)
- Licensed under the [MIT License](LICENSE).
