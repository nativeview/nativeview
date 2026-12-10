<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-haptics`

[![crates.io](https://img.shields.io/crates/v/nativeview-haptics.svg)](https://crates.io/crates/nativeview-haptics)
[![docs.rs](https://docs.rs/nativeview-haptics/badge.svg)](https://docs.rs/nativeview-haptics)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/haptics) · [API Reference](https://docs.rs/nativeview-haptics) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/haptics)

Cross-platform tactile haptic feedback for **Native View Engine**.

`nativeview-haptics` provides declarative node haptics (`NodeHapticExt` / [`Haptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=Haptic)) that fire
pre-dispatch with zero steady-state allocations, imperative playback and batching
([`HapticsBackend`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBackend) / [`DirectHapticsClient`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=DirectHapticsClient) / [`HapticsBatch`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBatch)), and deterministic in-memory
recording ([`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics)) for headless tests.

## Quick Start

```rust
use nativeview_haptics::{
    HapticsBackend, ImpactStyle, MemoryHaptics, NotificationHaptic, RecordedHaptic,
};

let haptics = MemoryHaptics::new();
haptics.impact(ImpactStyle::Medium).expect("impact");
haptics.notification(NotificationHaptic::Success).expect("notification");
haptics.selection().expect("selection");

assert_eq!(
    haptics.log(),
    vec![
        RecordedHaptic::Impact(ImpactStyle::Medium),
        RecordedHaptic::Notification(NotificationHaptic::Success),
        RecordedHaptic::Selection,
    ],
);
```

## Platforms

- **iOS / macOS / watchOS:** `UIFeedbackGenerator` (iOS), `NSHapticFeedbackManager` (macOS Force Touch), and `WKInterfaceDevice` (watchOS).
- **Android & Jetpack Compose:** `LocalHapticFeedback`, `View.performHapticFeedback` (no `VIBRATE` permission required), and `VibratorManager` / `Vibrator` fallback.
- **Windows:** `Windows.Devices.Haptics.SimpleHapticsController` (haptic touchpads and Windows Ink pens).
- **Web:** `navigator.vibrate` PWM patterns on Android/Chromium, plus a lazy `<input type="checkbox" switch>` trusted-tap overlay on iOS 17.4+ Safari (`nativeview-haptics-web`).
- **Linux:** Returns [`NvModStatus::Unsupported`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=NvModStatus%3A%3AUnsupported) honestly; declarative triggers swallow it silently.
- **Headless / Tests:** [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics) records all triggers on every target.

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `spec` | Yes | [`HapticsBackend`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBackend), [`DirectHapticsClient`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=DirectHapticsClient), [`HapticsBatch`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBatch), [`Haptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=Haptic) table, [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics) |
| `view` | No | `NodeHapticExt` (`.haptic`, `.haptic_on`, `.haptic_down`, `.haptic_long_press`, `.haptic_snap`) and automatic `ReactiveSurface` pre-dispatch |
| `runtime` | No | `HapticPressInterceptor` and `install_haptics_runtime` for `SurfaceRuntime` |
| `native` | No | `NativeHaptics` OS backend (keep disabled in dynamically loaded app crates) |

## Guides

See the colocated guides in `packages/modules/haptics/docs/`:
- [Overview](https://nativeview.org/docs/modules/haptics)
- [Getting Started](https://nativeview.org/docs/modules/haptics/getting-started)
- [Testing & Platform Behavior](https://nativeview.org/docs/modules/haptics/testing-and-platforms)

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
