<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-app-scene`

[![crates.io](https://img.shields.io/crates/v/nativeview-app-scene.svg)](https://crates.io/crates/nativeview-app-scene)
[![docs.rs](https://docs.rs/nativeview-app-scene/badge.svg)](https://docs.rs/nativeview-app-scene)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/app-scene) · [API Reference](https://docs.rs/nativeview-app-scene) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/app-scene)

Multi-window and multi-surface lifecycle, process presence (`Standard`, `Accessory`, `Adaptive`),
anchored flyouts and popovers, parent-owned modal sheets, Picture-in-Picture, app badges, and
display work-area metrics for Native View Engine applications.

## Quickstart

```rust
use nativeview_app_scene::{
    AppPresence, AppProgress, AppSceneBackend, MemoryAppScene, ScreenRect, Size2f, SurfaceOpenSpec,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scene = MemoryAppScene::new();
    scene.set_app_presence(AppPresence::Adaptive)?;
    scene.set_app_progress(AppProgress::Indeterminate)?;

    let settings_id = scene.open_surface(SurfaceOpenSpec::secondary_singleton(
        "settings", "Settings", 680.0, 480.0,
    ))?;
    assert_eq!(scene.effective_presence(), AppPresence::Standard);

    let flyout = SurfaceOpenSpec::status_flyout(
        "popover",
        1,
        Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
        Size2f::new(340.0, 480.0),
    );
    let _flyout_id = scene.toggle_surface(flyout)?.expect("flyout opened");

    scene.set_app_progress(AppProgress::Normal(75))?;
    scene.set_app_progress(AppProgress::Clear)?;
    scene.close_surface(settings_id, true)?;
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);
    Ok(())
}
```

Progress is app-wide. The Dock, Windows taskbar and compatible terminals show a percentage,
an indeterminate indicator, or a paused or failed operation. Linux launchers receive the
percentage and use urgency for errors. Web and mobile hosts accept updates without changing
the badge. Clear the indicator when work finishes.

## Platform Support

Backed by native platform leaves on macOS (AppKit), iOS/iPadOS/visionOS (UIKit), Windows
(Win32), Linux (GTK4 and Qt6), Android (Kotlin `Activity` / bottom sheets / PiP), Web
(`wasm32` `window.open`, Document PiP, `[popover]`, MV3 extension popups), JS/TS, and
Dart/Flutter, plus deterministic headless testing via [`MemoryAppScene`](https://docs.rs/nativeview-app-scene/latest/nativeview_app_scene/?search=MemoryAppScene).

See the full guides in `docs/` (rendered at <https://nativeview.org/docs/modules/app-scene>)
for component wiring, anchored flyout sizing and debounce, close-request vetoes, host
coordination (`HostAppScene`), and per-platform capability details.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
