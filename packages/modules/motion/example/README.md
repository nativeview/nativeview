# `nativeview-motion` Standalone Showcase Example

Interactive cross-platform showcase exercising declarative `nv.motion` transitions (`SpringSpec::snappy`, `SpringSpec::bouncy`, `EasingCurve::EaseInOut`, `EasingCurve::Step`, mid-flight retargeting, and `prefers-reduced-motion` instant snap) across Skia desktop (`MotionDriver`) and Web WASM (`MotionWebSystem` CSS transitions + `linear()` springs).

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/motion/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/motion/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/motion/example/Cargo.toml -- --screenshot /tmp/motion-showcase.png
```

## Run Native & Live Browser (`wasm32`) Verification

```bash
cargo test --manifest-path packages/modules/motion/example/Cargo.toml
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/motion/example/Cargo.toml --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/motion/example --target web --out-dir web/pkg -- --features web
```
