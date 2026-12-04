# `nativeview-backend-web`

Web DOM, SSR, hydration, and WASM `StoreBackend` (`packages/backends/web`, **Backend layer**) implementing Option 5 Hybrid CSS, streaming HTML, event delegation, and browser DOM patching.

## Key Public API

- `WebBackend`, `HydrationReport`, `HydrationMismatch`, `SsrOutput`, `SsrDocumentOptions`
- Crate-root re-exports: `layout_to_css`, `style_to_css`, `KeyboardInsets`
- Public submodules: `canvas`, `native_view`, `streaming`

```rust
use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};

let mut backend = WebBackend::new();
backend.set_viewport(SurfaceId::ROOT, Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 });
assert_eq!(backend.viewport().width, 1024.0);
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-tables`, `nativeview-engine`, `nativeview-store`, `base64`, and `wasm32`-gated `wasm-bindgen`/`web-sys`.
- **Must NOT depend on**: `dioxus*`, `skia-safe`, `serde_json`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-backend-web
```
