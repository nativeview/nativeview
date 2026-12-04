# `nativeview-backend-skia-desktop`

Module-free Skia desktop windowing, GPU swapchain presentation, input/IME/scroll/drag routing,
hot-reload, and multi-window host runtime built on `winit` and `nativeview-backend-skia`.

Optional capabilities (OS host services, component table systems, accessibility tree adapters,
debug overlays, and native pasteboards) are injected by thin runnable shells such as
`hosts/skia-shell` through [`DesktopHostBridge`], [`A11yWindowAdapter`], [`DebugOverlayHost`],
and [`TextExchange`].

```rust,no_run
use std::path::{Path, PathBuf};
use nativeview_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
use nativeview_backend_skia_desktop::{
    DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopSession, DesktopWindowHost,
    MinimalDesktopHostBridge,
};
use nativeview_engine::Viewport;

// 1. Live multi-window desktop host over a hot-swappable app cdylib:
let bridge = MinimalDesktopHostBridge::new();
let _host = DesktopWindowHost::new_with_bridge(
    PathBuf::from("libmy_app.dylib"),
    DesktopPreviewOptions::default(),
    bridge,
);

// 2. Headless or custom-embedded DesktopSession over any DesktopApp:
struct MyApp;
impl DesktopApp for MyApp {
    fn generation(&self) -> u64 { 1 }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
    fn reload(&mut self, _p: &Path, _s: SurfaceId) -> Result<u64, DesktopHostError> { Ok(1) }
}

let mut session = DesktopSession::new(
    MyApp,
    SurfaceId::ROOT,
    Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    ColorRgba::rgb(15, 23, 42),
    false,
);
let _ = session.ingest_frame();
```
