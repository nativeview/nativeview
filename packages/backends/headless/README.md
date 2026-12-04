# `nativeview-backend-headless`

Pure-Rust headless `StoreBackend` (`packages/backends/headless`, **Backend layer**) generic over any `nativeview_layout::StoreLayoutEngine` (defaulting to `nativeview_layout::TaffyStoreLayout`) for fast offscreen layout, hit-testing, and Frame-0 scene verification.

## Key Public API

- `HeadlessBackend<L = nativeview_layout::TaffyStoreLayout>`
- `InteractionTracker`

```rust
use nativeview_abi::SurfaceId;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};

let mut backend = HeadlessBackend::new();
backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
assert_eq!(backend.viewport().width, 800.0);
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-tables`, `nativeview-engine`, `nativeview-layout`, `nativeview-store`.
- **Must NOT depend on**: `dioxus*`, `web-sys`, `skia-safe`, `serde_json`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-backend-headless
```
