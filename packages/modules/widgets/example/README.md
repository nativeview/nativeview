# NV Widgets Example App (`packages/modules/widgets/example`)

Cross-platform end-to-end reference app colocated inside `packages/modules/widgets` exercising `nativeview-widgets`, `nativeview-widgets-dioxus`, and all 5 widget primitives (`nativeview-toggle`, `nativeview-progress`, `nativeview-date-text`, `nativeview-gauge`, `nativeview-svg`) from one shared Rust Dioxus provider crate across iOS Simulator (`.app` + WidgetKit `.appex`), Android Emulator (zero-AndroidX APK with `arm64-v8a` JNI + `NvAppWidgetProvider`), and Windows 11 (Adaptive Cards 1.5 + MSIX COM `IWidgetProvider`).

## Widgets Included

- **`todos`** — Interactive checklist with `Switch` (`#[widget_action]` + `ToggleAction`), completion `Progress`, `privacy_sensitive()` redaction, and HLC outbox persistence (`WidgetOutboxStore`).
- **`focus`** — Live countdown timer with `DateText` (`BoundedCountdown`), `Progress` (`timer_interval`), baked `svg_picture!` icon, and `+5 min` `Button`.
- **`status`** — System status dashboard with circular `Gauge` rings, baked `svg_picture!` icon, and live sample refresh.

## Build & Verify

```bash
# Rust tests + Clippy
cargo test --manifest-path packages/modules/widgets/example/Cargo.toml
cargo clippy --manifest-path packages/modules/widgets/example/Cargo.toml --no-deps --all-targets -- -D warnings

# iOS Simulator .app + embedded WidgetKit .appex (Swift 6 -warnings-as-errors)
./packages/modules/widgets/example/ios/build-simulator.sh

# Android Emulator zero-AndroidX APK (arm64-v8a NDK JNI + RemoteViews AppWidgetProviders)
./packages/modules/widgets/example/android/build-apk.sh

# Windows 11 Adaptive Cards 1.5 + COM/MSIX IWidgetProvider (PowerShell on Windows 11)
pwsh -File packages/modules/widgets/example/windows/build-windows.ps1
```
