# `nativeview-haptics` Standalone Showcase Example

Interactive cross-platform showcase exercising declarative `nv.haptic` (`Haptic` 1-word 4-trigger sparse table, `NodeHapticExt` / `view!` `haptic:`, `haptic_down:`, and `haptic_long_press:` props, `HapticTrigger::{PressActivate, PressDown, LongPress, Snap}`, all 9 `PressHaptic` selection/impact/notification presets, `Switch` C1 `ToggleOn`/`ToggleOff` haptics, and global mute/restore teardown) across pure-spec Skia desktop preview (`MemoryHaptics` Direct-FFI; OS `NativeHaptics` is supplied by host shells such as `hosts/skia-shell`) and Web (`WebHaptics` PWM `navigator.vibrate` + `HapticWebSystem` iOS Safari switch overlay).

## Run Desktop Skia Window (Pure-Spec Direct-FFI Preview)

```bash
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/haptics/example/Cargo.toml -- --screenshot /tmp/haptics-showcase.png
```

## Run Native Headless, Interceptor & Skia Verification

```bash
cargo test --manifest-path packages/modules/haptics/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

On a fresh checkout, materialize generated Web PWM policy files first with `cargo xtask codegen abi`:

```bash
cargo xtask codegen abi
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/haptics/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

Run `cargo xtask codegen abi` first on a fresh checkout so `packages/modules/haptics/web/js/nv_haptics_web_policy.generated.js` exists:

```bash
cargo xtask codegen abi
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
