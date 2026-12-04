# `nativeview`

Umbrella facade crate for the Native View Engine (`nativeview`), re-exporting the core data-oriented `NodeStore` IR, reactive view layer (`nativeview-view` / `nativeview-reactive` / `nativeview-style`), app bridge (`nativeview-app`), OKLCH themed UI kit, router, RPC/query/sync/SSR framework crates, rendering backends (`headless`, `skia`, `web`), and Wave 1 capability modules behind Cargo features.

## Quick Start

Add `nativeview` to your `Cargo.toml`:

```toml
[dependencies]
nativeview = "0.1"
```

Default features enable `core`, `ui`, and `router`. Enable additional capabilities as needed:

- `headless` — headless semantic/layout testing & Frame-0 prerender (`nativeview::backends::headless`)
- `desktop` — embedded winit + Skia desktop runner (`nativeview::backends::skia`, `skia_desktop`)
- `web` — browser WASM DOM + hydration runtime (`nativeview::backends::web`, `web_runtime`)
- `ssr` — streaming Declarative Shadow DOM SSR over Hyper (`nativeview::ssr`)
- `rpc`, `rpc-web`, `rpc-wasip2`, `rpc-wire` — typed integer-keyed CBOR RPC across Hyper, browser fetch, WASI-P2, and QUIC/WebTransport/WSS
- `query` — reactive flat-SoA query cache & optimistic mutations (`nativeview::query`)
- `sync`, `sync-web`, `sync-server` — multiplayer CRDT & presence sync (`nativeview::sync`)
- `fullstack` — preset enabling `ui`, `router`, `rpc`, `query`, `ssr`, and `sync`
- `docs` — Fumadocs-inspired documentation shell (`nativeview::docs`, `nativeview::mdx`)
- `tv` — spatial D-Pad / Gamepad focus engine (`nativeview::modules::tv`)
- `codegen` — third-party capability module authoring kit (`nativeview::codegen`)
- `full` — all Wave 1 library features combined

## Usage

```rust,no_run
use nativeview::prelude::*;

#[component]
fn App() -> impl View {
    view! {
        Node {
            Text("Hello from NativeView")
        }
    }
}
```
