# NVE Widgets Demo (`examples/widgets-demo`)

Cross-platform end-to-end reference app exercising `nve-widgets`, `nve-widgets-dioxus`, and all 5 widget primitives (`nve-toggle`, `nve-progress`, `nve-date-text`, `nve-gauge`, `nve-svg`) from one shared Rust Dioxus provider crate across iOS Simulator (`.app` + WidgetKit `.appex`) and Android Emulator (zero-AndroidX APK with `arm64-v8a` JNI + `NveAppWidgetProvider`).

## Widgets Included

- **`todos`** — Interactive checklist with `Switch` (`#[widget_action]` + `ToggleAction`), completion `Progress`, `privacy_sensitive()` redaction, and HLC outbox persistence (`WidgetOutboxStore`).
- **`focus`** — Live countdown timer with `DateText` (`BoundedCountdown`), `Progress` (`timer_interval`), baked `svg_picture!` icon, and `+5 min` `Button`.
- **`status`** — System status dashboard with circular `Gauge` rings, baked `svg_picture!` icon, and live sample refresh.

## Build & Verify

```bash
# Rust tests + Clippy
cargo test --manifest-path examples/widgets-demo/Cargo.toml
cargo clippy --manifest-path examples/widgets-demo/Cargo.toml --no-deps --all-targets -- -D warnings

# iOS Simulator .app + embedded WidgetKit .appex (Swift 6 -warnings-as-errors)
./examples/widgets-demo/ios/build-simulator.sh

# Android Emulator zero-AndroidX APK (arm64-v8a NDK JNI + RemoteViews AppWidgetProviders)
./examples/widgets-demo/android/build-apk.sh

# Windows 11 Adaptive Cards 1.5 + COM/MSIX IWidgetProvider (PowerShell on Windows 11)
pwsh -File examples/widgets-demo/windows/build-windows.ps1
```
