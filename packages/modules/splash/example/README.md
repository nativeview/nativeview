# `nativeview-splash` Cove Wallet Example

Standalone example demonstrating native launch screen handoff (`SplashHandoff`) paired with `nativeview-motion` shared-element transitions (`LayoutGroup` and `.layout_id`) across Skia desktop, Web/WASM, and native mobile/desktop targets.

## What It Demonstrates

- Declarative `[app.splash]` configuration in `nativeview.toml` with light/dark cobalt backgrounds (`#1D42FF` / `#1128A8`), vector artwork (`assets/cove-cards.svg`), `image_width = 112`, and `hold = "manual"`.
- In-app handoff via `SplashHandoff::new(ready, |metrics| ..., || ...)`: holds the OS launch screen (`prevent_auto_hide`), aligns the in-app 3-card fan using live `SplashMetrics`, drops the OS splash via `SplashExit::instant()` after frame 1 mounts, and swaps to the stacked wallet home screen when `ready` turns `true`.
- Shared-element card flight: three cards (`cove-card-everyday`, `cove-card-savings`, `cove-card-travel`) scoped by `LayoutGroup::provide("cove-splash")` fly and un-tilt from their splash fan angles (`-14°`, `-3°`, `+8°`) into the stacked wallet deck using `starting_pose` and `SpringSpec::snappy()`.
- Replay and exit-mode controls on the home screen to inspect `SplashState`, `SplashMetrics`, and `Instant` / `Fade` / `ScaleFade` exit parameters.

## Running and Testing

```bash
# Headless unit + CPU-Skia tests
cargo test --manifest-path packages/modules/splash/example/Cargo.toml

# Headless CPU-Skia smoke run (optional splash/home PNG output)
cargo run --manifest-path packages/modules/splash/example/Cargo.toml -- --smoke

# Live Skia desktop window (412x844)
cargo run --manifest-path packages/modules/splash/example/Cargo.toml

# Check Web/WASM target
cargo check --manifest-path packages/modules/splash/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web
```
