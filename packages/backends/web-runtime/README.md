<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-web-runtime`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-web-runtime.svg)](https://crates.io/crates/nativeview-backend-web-runtime)
[![docs.rs](https://docs.rs/nativeview-backend-web-runtime/badge.svg)](https://docs.rs/nativeview-backend-web-runtime)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-web-runtime) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/web-runtime)

Module-free browser and mirror-DOM web session, async wake pacing, Direct-FFI host bridge,
multi-window coordination, and dev pairing runtime for Native View Engine.

`nativeview-backend-web-runtime` connects any [`WebSessionApp`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebSessionApp) (or reactive
[`ReactiveWebApp`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=ReactiveWebApp)) to [`nativeview_backend_web::WebBackend`](https://docs.rs/nativeview-backend-web/latest/nativeview_backend_web/?search=WebBackend) via [`WebAppSession`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebAppSession) — running
identically on `wasm32` browsers and native Rust test harnesses (`web-dom-mirror`) without
pulling in any capability module dependencies.

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate with `features = ["web"]` (re-exported as `nativeview::backends::web_runtime`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Mount a reactive view into a [`WebAppSession`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebAppSession), render Frame 0, and inspect the generated
HTML or SSR output on any target (native or `wasm32`):

```rust
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::{ReactiveWebApp, WebAppSession};
use nativeview_engine::Viewport;
use nativeview_view::{view, Node, ReactiveSurface, Text, View};

fn hello_view() -> impl View {
    view! {
        Node {
            Text("Hello Web Runtime")
        }
    }
}

let surface = ReactiveSurface::new(SurfaceId::ROOT, hello_view);
let app = ReactiveWebApp::from_surface(surface, |_reg| {});
let mut session = WebAppSession::with_app(
    SurfaceId::ROOT,
    Box::new(app),
    WebBackend::new(),
    Viewport { width: 1280.0, height: 720.0, scale_factor: 1.0 },
);

session.render_initial().expect("render Frame 0");
assert!(session.node_count() >= 2);
assert!(session.render_html().contains("Hello Web Runtime"));
```

## Feature Flags

| Feature | Enables | Key Items |
| :--- | :--- | :--- |
| *(default)* | [`WebAppSession`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebAppSession), [`ReactiveWebApp`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=ReactiveWebApp), [`WebDirectState`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebDirectState), [`RafVsyncPacer`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=RafVsyncPacer), [`WakeScheduler`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WakeScheduler) | `session`, `host`, `wake` (`wasm` on `wasm32`) |
| `hydrate` | Positional SSR DOM hydration (`hydrate_reactive_app_with`) and 0ms `WebSnapshotStore` snapshot persistence without pulling `ssr` or `base64` | `wasm::api`, `wasm::snapshot` (`wasm32` only) |
| `ssr` | Server/client SSR rendering (`SsrRenderResult`, `render_html`) | `wasm::ssr`, `session` |
| `dev` | `nv dev` v2 binary hot-reload (`HotReloadAction`) and `NvWireFrame` thin-client pairing (`PairedWebSession`, `PairClientMachine`); enables `hydrate` + `ssr` | `pairing`, `session::hot_reload` |
| `multi-window` | Secondary popup window coordination and `BroadcastChannel` sync (`WebMultiWindowHost`, `PopupWindowSpec`) | `multi_window` |
| `wasm-bindgen-exports` | Opt-in `#[wasm_bindgen]` JavaScript exports for runnable browser shells (`SsrRenderResult`, `WebPopupController`) | `wasm` (`wasm32` only) |

## Architecture & Key Modules

- [`session`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=session): [`WebAppSession`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebAppSession), [`WebSessionApp`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebSessionApp), [`ReactiveWebApp`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=ReactiveWebApp), [`OwnedHostBridge`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=OwnedHostBridge),
  and frame tick/snapshot orchestration.
- [`host`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=host): Lightweight Direct-FFI host state ([`WebDirectState`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebDirectState), [`DirectOpsEntry`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=DirectOpsEntry),
  [`WebDirectCompletion`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebDirectCompletion), [`WebDirectEvent`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WebDirectEvent)) without pulling in native runtime crates.
- [`wake`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=wake): Portable `requestAnimationFrame` + one-shot `setTimeout` pacing
  ([`RafVsyncPacer`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=RafVsyncPacer), [`WakeScheduler`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=WakeScheduler), [`RafDriverHooks`](https://docs.rs/nativeview-backend-web-runtime/latest/nativeview_backend_web_runtime/?search=RafDriverHooks)).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
