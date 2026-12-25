<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview`

[![crates.io](https://img.shields.io/crates/v/nativeview.svg)](https://crates.io/crates/nativeview)
[![docs.rs](https://docs.rs/nativeview/badge.svg)](https://docs.rs/nativeview)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

[Website](https://nativeview.org) · [Documentation](https://nativeview.org/docs) · [Live Examples](https://nativeview.org/examples) · [API Reference](https://docs.rs/nativeview)

Cross-platform Rust UI engine driving **real platform-native views**, **Skia GPU canvases**,
and **Web WASM + Streaming SSR** from one zero-copy binary IR — with fine-grained push-pull
signals, an OKLCH accessible UI kit, typed CBOR RPC, and multiplayer CRDT sync.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

## Quick Start

Add `nativeview` to your `Cargo.toml` (default features enable `core`, `ui`, `router`, and `web-dom`):

```toml
[dependencies]
nativeview = { version = "=0.2.0", features = ["desktop"] }
# Or pick a preset: "headless", "tui", "web", "ssr", "fullstack", "sync", "tv", "docs", "codegen"
```

Write declarative components with [`view!`](https://docs.rs/nativeview/latest/nativeview/?search=view%3A%3Aview), [`#[component]`](https://docs.rs/nativeview/latest/nativeview/?search=component),
and fine-grained [`Signal`](https://docs.rs/nativeview/latest/nativeview/?search=reactive%3A%3ASignal)s:

```rust
use nativeview::prelude::*;

#[component]
fn CounterCard() -> impl View {
    let count = Signal::new(0i32);

    view! {
        ThemeProvider {
            Card(nv_style: TypedStyle::new().padding(16.0).gap(12.0).radius(12.0)) {
                Text("Hello from NativeView")
                Text(move || format!("Count: {}", count.get()))
                Button(
                    variant: ButtonVariant::Primary,
                    on_press: move |()| count.set(count.get() + 1),
                ) {
                    Text("Increment")
                }
            }
        }
    }
}
```

## Testing UI Headlessly (Zero Window Required)

Enable `features = ["headless"]` to mount any [`View`](https://docs.rs/nativeview/latest/nativeview/?search=view%3A%3AView), compute real Taffy
Flexbox/Grid layout, and inspect the resulting tree in unit tests:

```rust
use nativeview::abi::FrameId;
use nativeview::backends::headless::HeadlessBackend;
use nativeview::engine::{StoreBackend, Viewport};
use nativeview::prelude::*;

#[component]
fn Greeting() -> impl View {
    view! {
        Node(test_id: "root", style: TypedStyle::new().padding(12.0)) {
            Text("NativeView Headless")
        }
    }
}

let mut surface = ReactiveSurface::new(SurfaceId::ROOT, Greeting::new);
let mut backend = HeadlessBackend::new();
backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });

surface.commit_to(FrameId(1), &mut backend).expect("commit");
let tree = backend.render_ascii_tree(surface.store());
assert!(tree.contains("NativeView Headless"));
```

## Feature Flags

| Feature | Enables | Key Modules |
| :--- | :--- | :--- |
| `core` *(default)* | Data-oriented `NodeStore`, `view!`, push-pull signals, `TypedStyle`, C ABI | `store`, `view`, `reactive`, `style`, `app`, `engine`, `abi` |
| `ui` *(default)* | OKLCH 4-polarity design system, 40+ accessible primitives, i18n, UI modules | `ui`, `i18n`, `modules` |
| `router` *(default)* | Type-safe nested routing, tabs, modals, and browser history | `router` |
| `web-dom` *(default)* | Browser JS/DOM integration (`wasm-bindgen`/`web-sys`/`js-sys`) on `wasm32`; disable for non-browser WASM guests | Forwarded to framework crates |
| `devtools` | Opt-in DevTools table reflection, component provenance, and binary protocol | Forwarded to core & desktop crates |
| `headless` | Pure-Rust Taffy layout, hit-testing, semantics, and Frame-0 testing | [`backends::headless`](https://docs.rs/nativeview-backend-headless), [`layout`](https://docs.rs/nativeview-layout) |
| `desktop` | Embedded `winit` + Skia desktop runner (`Metal` / `Vulkan` / `D3D12` / CPU) | [`backends::skia`](https://docs.rs/nativeview-backend-skia), [`skia_desktop`](https://docs.rs/nativeview-backend-skia-desktop), [`runtime`](https://docs.rs/nativeview-runtime) |
| `tui` | Terminal cell-grid backend (`TuiBackend`), 20 TUI module leaves, and motion hooks | [`backends::tui`](https://docs.rs/nativeview-backend-tui), [`tui`](https://docs.rs/nativeview/latest/nativeview/?search=tui), [`layout`](https://docs.rs/nativeview-layout) |
| `web-core` | Minimal Web DOM backend, runtime, and islands without optional `web-*` module presets or `ssr` | [`web`](https://docs.rs/nativeview/latest/nativeview/?search=web), [`backends::web`](https://docs.rs/nativeview-backend-web), [`backends::web_runtime`](https://docs.rs/nativeview-backend-web-runtime) |
| `web-hydrate` | Opt-in positional SSR DOM hydration on top of `web-core` (zero `ssr`/`base64` dependency) | `web-core` + `hydrate` |
| `web` | Standard browser WASM DOM preset (`web-core` + `web-html`, `web-accessibility`, `web-link`, `web-image`, `web-svg`, `web-motion`, `web-paint-effects`, `web-controls`) | [`web`](https://docs.rs/nativeview/latest/nativeview/?search=web), [`backends::web`](https://docs.rs/nativeview-backend-web), [`backends::web_runtime`](https://docs.rs/nativeview-backend-web-runtime) |
| `ssr` | Semantic HTML5 SSR, out-of-order streaming Declarative Shadow DOM SSR over Hyper, and 0ms snapshots (enables `web`) | [`ssr`](https://docs.rs/nativeview-ssr), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`query`](https://docs.rs/nativeview-query) |
| `rpc` / `rpc-web` / `rpc-wasip2` / `rpc-wire` | Integer-keyed CBOR RPC across Hyper, Fetch, WASI-P2, and QUIC/WT/WSS | [`rpc`](https://docs.rs/nativeview-rpc), [`server`](https://docs.rs/nativeview-server), [`http_hyper`](https://docs.rs/nativeview-http-hyper), [`http_web`](https://docs.rs/nativeview-http-web), [`http_wasip2`](https://docs.rs/nativeview-http-wasip2) |
| `query` | Flat-SoA reactive query cache, optimistic layers, and `NV0Q` hydration | [`query`](https://docs.rs/nativeview-query), [`query_view`](https://docs.rs/nativeview-query-view) |
| `sync` / `sync-web` / `sync-server` | Sans-I/O CRDT [`SyncDoc`](https://docs.rs/nativeview-sync) rooms and zero-alloc presence | [`sync`](https://docs.rs/nativeview-sync), [`sync_view`](https://docs.rs/nativeview-sync-view), [`sync_web`](https://docs.rs/nativeview-sync-web), [`sync_server`](https://docs.rs/nativeview-sync-server) |
| `fullstack` | Convenience preset: `ui` + `router` + `rpc` + `query` + `ssr` + `sync` | All fullstack modules |
| `editor` | Headless collaborative CRDT block editor model, commands, and undo/redo | [`editor`](https://docs.rs/nativeview-editor) |
| `markdown` / `markdown-math` | Standalone Markdown/MDX views, streaming renderer, native editor, optional LaTeX math | [`markdown`](https://docs.rs/nativeview-markdown), [`mdx`](https://docs.rs/nativeview-mdx), [`math`](https://docs.rs/nativeview-math) (`markdown-math`) |
| `docs` | Documentation site shell & MDX/syntax highlighting | [`docs`](https://docs.rs/nativeview-docs), [`markdown`](https://docs.rs/nativeview-markdown), [`mdx`](https://docs.rs/nativeview-mdx) |
| `tv` | 2D geometric spatial D-Pad / Gamepad focus engine | [`modules::tv`](https://docs.rs/nativeview-tv) |
| `codegen` | Third-party hybrid module authoring and 6-language ABI codegen | [`codegen`](https://docs.rs/nativeview-codegen) |
| `full` | All Wave 1 library features combined | Everything |

## Runnable Examples

Run the bundled examples directly from the workspace:

```bash
cargo run -p nativeview --example 01_counter_headless --features headless
cargo run -p nativeview --example 02_styled_card --features headless
cargo run -p nativeview --example 03_multiplayer_sync --features sync
cargo run -p nativeview --example 04_typed_rpc --features rpc
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
