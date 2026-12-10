# `nativeview-splash`

Native OS launch screen configuration, hold/dismissal control, icon geometry metrics, and in-app handoff transitions for Native View Engine.

## Configuration (`nativeview.toml`)

Declare your launch screen once in `[app.splash]` and build with `nv build`:

```toml
[app.splash]
background = "#1D42FF"          # required #RRGGBB light-mode background
dark_background = "#1128A8"     # optional #RRGGBB dark-mode background (defaults to background)
image = "assets/logo.svg"       # optional .svg or .png artwork (light/default)
dark_image = "assets/dark.svg"  # optional .svg or .png artwork (dark appearance)
image_width = 120               # logical width in dp/pt/px (24..=512, default 120)
hold = "first-frame"            # "first-frame" (default) or "manual"
```

- `hold = "first-frame"` dismisses the native splash automatically after your app renders its first frame unless app code calls `prevent_auto_hide()`.
- `hold = "manual"` keeps the native splash visible until app code explicitly dismisses it via `SplashHandoff` or `SplashHandle::hide(...)`.

## Reactive Handoff (`feature = "view"`)

Wrap your root view in `SplashHandoff` to coordinate initialization and dismissal:

```rust,ignore
use nativeview_reactive::LocalSignal;
use nativeview_splash::SplashHandoff;
use nativeview_view::{component, view, View};

// Native fade dismissal once `ready` becomes `true`:
#[component]
pub fn App() -> impl View {
    let ready = LocalSignal::new(false);
    SplashHandoff::fade(ready, 240, || home_view())
}

// Or scale-and-fade dismissal (1.08x over 240 ms):
#[component]
pub fn AppScaleFade() -> impl View {
    let ready = LocalSignal::new(false);
    SplashHandoff::scale_fade(ready, 240, 1.08, || home_view())
}

// Or in-app handoff (aligning to OS `SplashMetrics` and swapping to `home_view` when `ready`):
#[component]
pub fn AppCustomHandoff() -> impl View {
    let ready = LocalSignal::new(false);
    SplashHandoff::new(
        ready,
        move |metrics| in_app_splash_view(metrics),
        || home_view(),
    )
}
```

- `SplashHandoff::new(ready, splash_view, content_view)` calls `prevent_auto_hide()` on mount, passes the live `SplashMetrics` to `splash_view(metrics)` while `!ready`, dismisses the OS splash with `SplashExit::instant()` after frame 1 paints, and switches to `content_view()` when `ready` becomes `true` (supporting shared-element transitions with `nativeview-motion` `LayoutGroup` / `.layout_id(...)`).
- `SplashHandoff::fade(ready, duration_ms, content_view)` and `SplashHandoff::scale_fade(ready, duration_ms, scale, content_view)` keep the OS launch screen visible while `!ready` and run the animated exit once `ready` is `true` and the first content frame has painted.
- Customize any `SplashHandoff` with `.prevent_auto_hide(bool)`, `.with_splash(handle)`, or `.with_exit(exit)`.
- Access the current handle inside any component with `use_splash()` (returns a no-op handle if none is provided) or `try_use_splash()`, and inject a custom backend with `provide_splash(handle)` or `provide_splash_backend(Arc::new(backend))`.

## Direct Control & Headless Testing

Use `SplashHandle` directly for imperative control, or pair it with `MemorySplash` in headless tests to assert hold/hide transitions and geometry metrics without an OS window:

```rust
use std::sync::Arc;
use nativeview_splash::{
    MemorySplash, SplashExit, SplashHandle, SplashMetrics, SplashState,
};

let mem = Arc::new(
    MemorySplash::with_metrics(SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 150.0,
        icon_y: 366.0,
        icon_width: 112.0,
        icon_height: 112.0,
        viewport_width: 412.0,
        viewport_height: 844.0,
    })
    .with_deferred_settling(true),
);
let splash = SplashHandle::new(mem.clone());

splash.prevent_auto_hide().unwrap();
assert!(mem.auto_hide_prevented());
assert_eq!(splash.state().unwrap(), SplashState::Visible);

let m = splash.metrics().unwrap();
assert!(m.has_icon_rect);
assert_eq!((m.icon_width, m.icon_height), (112.0, 112.0));

splash.hide(SplashExit::scale_fade(240, 1.08)).unwrap();
assert_eq!(splash.state().unwrap(), SplashState::Hiding);

assert!(mem.finish_hide());
assert_eq!(splash.state().unwrap(), SplashState::Hidden);
assert_eq!(mem.last_exit(), Some(SplashExit::scale_fade(240, 1.08)));
```

### Exit Transitions & Limits

- `SplashExit::instant()` — zero-duration removal (`duration_ms == 0`).
- `SplashExit::fade(duration_ms)` / `SplashExit::default_fade()` — opacity fade (`0..=5000` ms, default `240` ms).
- `SplashExit::scale_fade(duration_ms, scale)` / `SplashExit::default_scale_fade()` — scale + opacity fade (`0..=5000` ms, scale `0.50..=3.00`, default `1.08`).
- `SplashMetrics` reports `visible`, `has_icon_rect`, `icon_x`, `icon_y`, `icon_width`, `icon_height`, `viewport_width`, and `viewport_height` in logical coordinates (`dp`/`pt`/`px`).
- All host leaves degrade `ScaleFade` zoom transforms under system reduced-motion settings.

## Platform Behavior

- **iOS**: `nv build -t ios` compiles `Assets.xcassets` via `xcrun actool` into `Assets.car` (`NvSplashBackground` color set with optional dark appearance and `NvSplashImage` image set at `@1x`/`@2x`/`@3x`) and emits `UILaunchScreen` in `Info.plist`. At runtime, the UIKit overlay holds the launch appearance across first frame and reports icon coordinates in window points.
- **Android**: `nv build -t android` generates `Theme.NvSplash`, `values/colors.xml` (+ `values-night/colors.xml`), `values-v31/styles.xml`, `drawable/nv_splash_layer.xml`, and `mdpi`–`xxxhdpi` 288 dp adaptive splash bitmaps packaged with `aapt2` (or Gradle/AGP for Compose). On Android 12+ (API 31+), the host uses the platform `android.window.SplashScreen` and `setOnExitAnimationListener`; on API 24–30, it uses a `FrameLayout` overlay (`SplashLegacyOverlay`) with zero AndroidX dependency.
- **Web**: `nv build -t web` copies splash artwork into `assets/` and injects `#nv-splash` (`data-nv-splash-hold`) and `#nv-splash-style` (including `@media (prefers-color-scheme: dark)`) directly into `index.html`. `WebSplash` drives `Fade` / `ScaleFade` via the Web Animations API (honoring `prefers-reduced-motion: reduce`), reads icon rects from `getBoundingClientRect()`, and removes both elements once hidden.
- **macOS**: `nv build -t macos` rasterizes `@1x`/`@2x` PNGs (`NvSplashImage`, optional `NvSplashImageDark`) into `Contents/Resources/` and writes `NvSplashBackground`, `NvSplashDarkBackground`, `NvSplashImageWidth`, `NvSplashHold`, and `NvSplashImage` into `Info.plist`. The AppKit host renders a matching overlay over the window content view.
- **Skia desktop**: `SkiaSplashHost` and `SkiaSplashPaintLayer` draw the centered splash overlay directly onto the Skia canvas with light/dark background switching and monotonic `tick(now_ms)` exit transitions.
- **Linux (GTK4 / Qt 6)**: Shared C11 state machine with a `GtkOverlay` host for GTK4 and a `QWidget` + `QPropertyAnimation` host for Qt 6 (following `QStyleHints` dark color scheme).
- **Windows**: `WS_EX_LAYERED` Win32 overlay window with per-monitor DPI scaling (`GetDpiForWindow`).
- **Dart & Flutter**: `DartSplashHost` bridges the host controller; `NvSplashOverlay` renders and animates the Flutter overlay using `AnimationController`, measures icon geometry via `RenderBox`, and respects `MediaQuery.disableAnimations`.

## Example

See [example/README.md](example/README.md) (`packages/modules/splash/example`) for a runnable Cove wallet demo pairing `[app.splash]` and `SplashHandoff::new` with a 3-card `nativeview-motion` shared-element transition across Web, Skia desktop, and native targets.

## Feature Flags

- `spec` *(default)*: `SplashState`, `SplashExit`, `SplashExitKind`, `SplashMetrics`, `SplashError`, `SplashHandle`, `SplashBackend`, `SplashRules`, `SPLASH_POLICY`, and `MemorySplash`.
- `view`: `SplashHandoff`, `use_splash`, `try_use_splash`, `provide_splash`, and `provide_splash_backend`.
- `native`: Native OS host leaf integration.
