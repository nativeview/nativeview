# `nativeview-splash`

Native OS launch screen hold, geometry metrics, and handoff transitions for Native View Engine.

## Overview

- **Hold & dismiss**: Call `prevent_auto_hide()` on startup to keep the OS launch screen visible while your app initializes, then call `hide(SplashExit::fade(240))` or `hide(SplashExit::scale_fade(240, 1.08))`.
- **Geometry handoff**: Query `metrics()` to read the OS launch icon bounding rectangle (`icon_x`, `icon_y`, `icon_width`, `icon_height`) and viewport dimensions (`viewport_width`, `viewport_height`), allowing an in-app splash view to align pixel-for-pixel before calling `hide(SplashExit::instant())`.
- **Reactive helper (`feature = "view"`)**: Wrap your root UI in `SplashHandoff::new(ready, splash_view, content_view)` for in-app shared-element handoff, or `SplashHandoff::fade(ready, 240, content_view)` for native fade dismissal.
- **Deterministic testing**: Use `MemorySplash` in headless tests to assert `auto_hide_prevented()`, `last_exit()`, `state()`, and deferred `Hiding -> Hidden` settling via `finish_hide()`.

## Quick Start

```rust
use std::sync::Arc;
use nativeview_splash::{MemorySplash, SplashExit, SplashHandle, SplashState};

let mem = Arc::new(MemorySplash::new());
let splash = SplashHandle::new(mem.clone());

splash.prevent_auto_hide().unwrap();
assert_eq!(splash.state().unwrap(), SplashState::Visible);

splash.hide(SplashExit::fade(240)).unwrap();
assert_eq!(splash.state().unwrap(), SplashState::Hidden);
assert_eq!(mem.last_exit(), Some(SplashExit::fade(240)));
```

## Feature Flags

- `spec` *(default)*: Direct-FFI spec types (`SplashState`, `SplashExit`, `SplashMetrics`), `SPLASH_POLICY`, `SplashRules`, `SplashHandle`, and `MemorySplash`.
- `view`: Enables `SplashHandoff`, `provide_splash`, `provide_splash_backend`, `try_use_splash`, and `use_splash` over `nativeview-view` and `nativeview-reactive`.
- `native`: Reserved for native OS host cores.
