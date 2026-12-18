<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-skia.svg)](https://crates.io/crates/nativeview-backend-skia)
[![docs.rs](https://docs.rs/nativeview-backend-skia/badge.svg)](https://docs.rs/nativeview-backend-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/skia)

Cross-platform GPU/CPU Skia [`StoreBackend`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=StoreBackend) for Native View Engine.

`nativeview-backend-skia` consumes `(&NodeStore, &ChangeSet)` directly with zero intermediate
serialization, computes layout through any [`StoreLayoutEngine`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=StoreLayoutEngine) (defaulting to
[`TaffyStoreLayout`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=TaffyStoreLayout)), maintains a local-space retained [`CompositorScene`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CompositorScene) with flat `Copy`
property trees, shapes Unicode/BiDi text via [`CosmicTextEngine`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CosmicTextEngine), and paints exclusively
through the Skia API — either onto an always-available CPU raster surface ([`CpuSkiaSurface`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CpuSkiaSurface))
or hardware GPU swapchains (`skia-metal`, `skia-vulkan`, `skia-d3d`).

Capability modules (`svg`, `canvas`, `image`, `motion`, 3P plugins) integrate at runtime via
[`SkiaTableSystem`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaTableSystem) and [`CompositorFrameHook`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CompositorFrameHook) with zero compile-time module dependencies.

Most desktop apps pair this crate with `nativeview-backend-skia-desktop` or depend on the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Commit a [`NodeStore`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=NodeStore) transaction to [`SkiaBackend`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaBackend) and rasterize a frame into a
[`PixelBuffer`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=PixelBuffer):

```rust
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Visual};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);
    tx.edit::<Layout>(card)
        .width(Length::points(120.0))
        .height(Length::points(60.0));
    tx.edit::<Visual>(card).background(Rgba::rgb(56, 189, 248));
    tx.commit_into(&mut changes);
}

let mut backend = SkiaBackend::new();
backend.set_viewport(
    SurfaceId::ROOT,
    Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 },
);
backend.commit(&store, &changes).expect("commit");

let mut pixels = PixelBuffer::new(200, 100);
backend.rasterize(&mut pixels, ColorRgba::rgb(15, 23, 42));
assert_eq!(pixels.get_rgb(20, 20), Some((56, 189, 248)));
```

## Feature Flags

| Feature | Enables | Platforms |
| :--- | :--- | :--- |
| `skia-metal` | Apple Metal hardware GPU swapchain & offscreen Ganesh context | macOS, iOS |
| `skia-vulkan` | Cross-platform Vulkan (`ash`) hardware GPU swapchain & offscreen context | Linux, Android, Windows, MoltenVK |
| `skia-d3d` | Direct3D 12 + DXGI flip-discard hardware GPU swapchain & offscreen context | Windows |

## Key Modules

- [`gpu`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=gpu): Unified [`GpuSwapchain`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=GpuSwapchain), [`GpuSurface`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=GpuSurface), [`CpuSkiaSurface`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CpuSkiaSurface), [`SkiaCanvasRenderer`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaCanvasRenderer),
  and hardware GPU presenters.
- [`retained`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=retained): Skia replay bridge over [`CompositorScene`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CompositorScene) and property-tree sync stats.
- [`table_system`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=table_system): Zero-dependency capability plugin seam ([`SkiaTableSystem`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaTableSystem),
  [`SkiaTableRegistry`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaTableRegistry), [`PluginCanvas`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=PluginCanvas), [`FramePaintLayers`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=FramePaintLayers)).
- [`text`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=text): HarfBuzz/Unicode [`CosmicTextEngine`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CosmicTextEngine), rich paragraph shaping, and [`EditHandler`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=EditHandler).
- [`frame_hook`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=frame_hook): Per-frame animation override integration ([`CompositorFrameHook`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CompositorFrameHook), [`CompositorFrameHookList`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=CompositorFrameHookList)).
- [`font`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=font): Embedded zero-dependency 5×7 ASCII bitmap fallback font.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
