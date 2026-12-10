<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-splash`

[![crates.io](https://img.shields.io/crates/v/nativeview-splash.svg)](https://crates.io/crates/nativeview-splash)
[![docs.rs](https://docs.rs/nativeview-splash/badge.svg)](https://docs.rs/nativeview-splash)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/splash) · [API Reference](https://docs.rs/nativeview-splash) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/splash)

Native OS launch screen configuration, hold/dismissal control, live icon geometry metrics,
and reactive handoff transitions for Native View Engine.

Declare a static launch screen once under `[app.splash]` in `nativeview.toml` so `cargo nv build`
generates the matching OS assets across iOS, Android, Web, and macOS. At runtime, hold the
launch screen until your app is ready, read the live OS icon bounds via [`SplashMetrics`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashMetrics), and
either dismiss with a native [`SplashExit`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashExit) (`Instant`, `Fade`, or `ScaleFade`) or hand off to
an in-app reactive view via `SplashHandoff` (`feature = "view"`).

## Quickstart

```rust
use std::sync::Arc;
use nativeview_splash::{MemorySplash, SplashExit, SplashHandle, SplashState};

let mem = Arc::new(MemorySplash::new());
let splash = SplashHandle::new(mem.clone());

splash.prevent_auto_hide()?;
assert_eq!(splash.state()?, SplashState::Visible);

splash.hide(SplashExit::fade(240))?;
assert_eq!(splash.state()?, SplashState::Hidden);
assert_eq!(mem.last_exit(), Some(SplashExit::fade(240)));
```

Inside `nativeview-view` components (`features = ["view"]`), use `SplashHandoff::fade`,
`SplashHandoff::scale_fade`, or `SplashHandoff::new` to coordinate readiness and post-paint
dismissal, or call `use_splash` for imperative control.

## Supported Platforms

| Platform | Launch Screen & Runtime Host |
| :--- | :--- |
| **iOS** | `UILaunchScreen` + `Assets.car` + UIKit `UIWindow` overlay |
| **Android** | `Theme.NvSplash` + API 31+ `android.window.SplashScreen` / API 24–30 `SplashLegacyOverlay` |
| **Web / PWA** | `#nv-splash` + `manifest.webmanifest` + `nativeview-splash-web` (`WebSplash`) |
| **macOS** | `Info.plist` + `@1x`/`@2x` PNGs + AppKit `NSView` overlay |
| **Skia Desktop** | `nativeview-splash-skia` (`SkiaSplashHost` + `SkiaSplashPaintLayer`) |
| **Linux (GTK4 / Qt 6)** | `GtkOverlay` / `QWidget` + `QPropertyAnimation` |
| **Windows** | Win32 `WS_EX_LAYERED` + `AlphaBlend` overlay with per-monitor DPI |
| **Dart & Flutter** | `DartSplashHost` + `NvSplashOverlay` |
| **Headless / Tests** | [`MemorySplash`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=MemorySplash) |

## Feature Flags

- `spec` *(default)*: [`SplashState`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashState), [`SplashExit`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashExit), [`SplashExitKind`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashExitKind), [`SplashMetrics`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashMetrics),
  [`SplashError`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashError), [`SplashHandle`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashHandle), [`SplashBackend`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashBackend), [`SplashRules`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SplashRules), [`SPLASH_POLICY`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=SPLASH_POLICY), and
  [`MemorySplash`](https://docs.rs/nativeview-splash/latest/nativeview_splash/?search=MemorySplash).
- `view`: `SplashHandoff`, `use_splash`, `try_use_splash`, `provide_splash`, and
  `provide_splash_backend`.
- `native`: Native OS host core integration.

## Documentation

Full guides covering `[app.splash]` configuration, `SplashHandoff`, `nativeview-motion`
shared-element handoff, headless testing, and platform details live in
[`packages/modules/splash/docs/`](https://nativeview.org/docs/modules/splash).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
