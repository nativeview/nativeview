# `nativeview-haptics` Standalone Showcase Example

Interactive showcase exercising declarative `nv.haptic` (`Haptic` 1-word 4-trigger sparse table, `NodeHapticExt` / `view!` `haptic:`, `haptic_down:`, and `haptic_long_press:` props, `HapticTrigger::{PressActivate, PressDown, LongPress, Snap}`, `PressHaptic` presets across selection/impact/notification/toggle, `Switch` C1 toggle haptics, and mute/clear teardown).

## Run Native Headless, Pre-Dispatch & Web-Decoration Verification

```bash
cargo test --manifest-path packages/modules/haptics/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

On a fresh checkout, materialize generated Web policy files first with `cargo xtask codegen abi`:

```bash
cargo xtask codegen abi
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/haptics/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/haptics/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/haptics/example/web/` with any static HTTP server and open `index.html`.

## Platform-Native Haptics Suites

`nativeview-haptics` ships platform leaves across Web (`WebHaptics` PWM `navigator.vibrate` + `HapticWebSystem` iOS Safari switch overlay), Apple (`UIFeedbackGenerator` / AppKit Force Touch), Android / Compose, Windows (`SimpleHapticsController`), C++, and Dart/Flutter:

```bash
cargo test -p nativeview-haptics --features view,runtime
cargo test -p nativeview-haptics-web
swift test --package-path packages/modules/haptics
```
