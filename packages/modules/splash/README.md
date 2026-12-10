<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-splash`

[![crates.io](https://img.shields.io/crates/v/nativeview-splash.svg)](https://crates.io/crates/nativeview-splash)
[![docs.rs](https://docs.rs/nativeview-splash/badge.svg)](https://docs.rs/nativeview-splash)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/splash) · [API Reference](https://docs.rs/nativeview-splash) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/splash)

Native OS launch screen hold, geometry metrics, and handoff transitions.

Declare your splash background and artwork in `nativeview.toml` under `[app.splash]`, hold
dismissal until initialization completes, inspect the OS icon bounding rectangle via
[`SplashMetrics`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashMetrics), and dismiss with a native fade, scale-and-fade, or in-app `SplashHandoff`.

# Quickstart

```rust
use std::sync::Arc;
use nativeview_splash::{
    MemorySplash, SplashError, SplashExit, SplashHandle, SplashMetrics, SplashState,
};

fn main() -> Result<(), SplashError> {
    let backend = Arc::new(MemorySplash::with_metrics(SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 150.0,
        icon_y: 366.0,
        icon_width: 112.0,
        icon_height: 112.0,
        viewport_width: 412.0,
        viewport_height: 844.0,
    }));
    let splash = SplashHandle::new(backend);

    splash.prevent_auto_hide()?;
    assert_eq!(splash.state()?, SplashState::Visible);
    assert!(splash.metrics()?.has_icon_rect);

    splash.hide(SplashExit::scale_fade(240, 1.08))?;
    assert_eq!(splash.state()?, SplashState::Hidden);
    Ok(())
}
```

# Platforms & Features

- **Platforms**: iOS (UIKit), macOS (AppKit), Android (API 31+ `SplashScreen` & API 24–30
  overlay, zero AndroidX), Web (`#nv-splash` + Web Animations API), Skia desktop
  (`SkiaSplashHost` + `SkiaSplashPaintLayer`), Linux (GTK4 / Qt 6), Windows (`WS_EX_LAYERED`),
  Dart/Flutter (`NvSplashOverlay`), and headless tests ([`MemorySplash`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=MemorySplash)).
- **Features**: `spec` (default core types & [`MemorySplash`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=MemorySplash)), `view` (`SplashHandoff`,
  `use_splash`, `provide_splash`), and `native` (opt-in OS host leaf integration).

See `packages/modules/splash/docs/index.mdx` for configuration, reactive handoff recipes,
platform setup, and troubleshooting, and `packages/modules/splash/example/` for a runnable demo.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
