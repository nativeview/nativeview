<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-skia-desktop`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-skia-desktop.svg)](https://crates.io/crates/nativeview-backend-skia-desktop)
[![docs.rs](https://docs.rs/nativeview-backend-skia-desktop/badge.svg)](https://docs.rs/nativeview-backend-skia-desktop)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-skia-desktop) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/skia-desktop)

Reusable, module-free Skia desktop windowing and runtime host (`winit` +
`nativeview-backend-skia`) for Native View Engine.

`nativeview-backend-skia-desktop` provides the cross-platform desktop runner powering both
standalone embedded Rust apps (`ReactiveSkiaApp` / [`run_reactive_app`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=run_reactive_app)) and hot-swappable
`cdylib` / paired remote shells ([`DesktopWindowHost`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopWindowHost)):

- **Multi-window GPU & CPU presentation**: Direct hardware swapchains (`skia-metal`,
  `skia-vulkan`, `skia-d3d`) with bounded GPU context-loss recovery and automatic `IOSurface` /
  `softbuffer` CPU fallback.
- **Unified input, IME, scroll physics & drag-and-drop**: Full pointer capture, keyboard/Tab
  focus traversal, smooth-wheel/momentum scroll chaining, and internal/OS drag-and-drop.
- **2-tier WebSocket hot reload & Frame-0 persistence**: Edits of the source shown without a build,
  state-preserving `cdylib` hot swap ([`HotAppSlot`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=HotAppSlot)), and `frame0.nv02` instant boot snapshots.
- **Strictly module-free seams**: Optional OS capabilities (accessibility, clipboard, visual
  inspector, Yoga layout, native plugins) plug in via [`DesktopHostBridge`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopHostBridge).

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate or run via `cargo nv dev`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Drive an in-process [`ReactiveSkiaApp`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=ReactiveSkiaApp) headlessly through [`DesktopSession`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopSession) (no OS window
required — ideal for tests, screenshots, and CI):

```rust
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia_desktop::{DesktopSession, ReactiveSkiaApp};
use nativeview_engine::Viewport;
use nativeview_view::{Node, Text};

let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, || {
    Node::new().child(Text("Hello from Skia Desktop"))
});

let mut session = DesktopSession::new(
    app,
    SurfaceId::ROOT,
    Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
    ColorRgba::rgb(15, 23, 42),
    false,
);
let pixels = session.render_and_rasterize().expect("render frame");
assert_eq!((pixels.width(), pixels.height()), (320, 180));
```

Or open a live desktop window with a single call:

```rust
use nativeview_backend_skia_desktop::{run_reactive_app, DesktopPreviewOptions};
use nativeview_view::{Node, Text};

run_reactive_app(DesktopPreviewOptions::default(), || {
    Node::new().child(Text("Hello Native View Engine"))
})
.expect("run desktop window");
```

## Feature Flags

| Feature | Enables | Platforms |
| :--- | :--- | :--- |
| `skia-metal` | Apple Metal hardware GPU swapchains via `nativeview-backend-skia/skia-metal` | macOS, iOS |
| `skia-vulkan` | Vulkan hardware GPU swapchains via `nativeview-backend-skia/skia-vulkan` | Linux, Android, Windows |
| `skia-d3d` | Direct3D 12 + DXGI hardware GPU swapchains via `nativeview-backend-skia/skia-d3d` | Windows |

## Key Modules

- [`session`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=session): Window-independent [`DesktopSession`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopSession) controller, Frame-0 pre-warming, and
  offscreen/swapchain presentation.
- [`host`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=host): Live multi-window [`DesktopWindowHost`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopWindowHost), [`SurfaceWindow`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=SurfaceWindow), [`DesktopHostBridge`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=DesktopHostBridge),
  and [`CoreHostServices`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=CoreHostServices).
- [`app`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=app): [`HotAppSlot`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=HotAppSlot) (`cdylib` hot-swap), [`HotReloadClient`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=HotReloadClient) (WebSocket), and
  [`RuntimeAppDesktopBridge`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=RuntimeAppDesktopBridge) / [`ReactiveSkiaApp`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=ReactiveSkiaApp).
- [`surface`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=surface): HiDPI [`physical_size`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=physical_size) reconciliation, [`recovery`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=recovery) circuit breaker, and
  per-window vsync pacing ([`VsyncPacerFactory`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=VsyncPacerFactory)).
- [`mod@pointer`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=pointer), [`key`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=key), [`input`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=input), [`scroll`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=scroll), [`drag`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=drag): Input, IME, focus, scroll physics,
  and drag-and-drop dispatch.
- [`a11y`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=a11y), [`debug_overlay`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=debug_overlay), [`text_exchange`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=text_exchange), [`macos_bundle`](https://docs.rs/nativeview-backend-skia-desktop/latest/nativeview_backend_skia_desktop/?search=macos_bundle): Module-free host seams.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
