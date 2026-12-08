# `nativeview-example-gauge-showcase`

Standalone interactive gauge showcase colocated inside `packages/modules/gauge/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-gauge` (`Gauge`, `GaugeStyle`, `GaugeValue`, and `Gauge::normalize`).

## What It Exercises

- **Side-by-side Linear and Circular gauges**:
  - Circular ring gauge (`GaugeStyle::Circular` / `GaugeStyle::CircularCapacity`) displaying progress arc and centered `value_text`.
  - Horizontal bar gauge (`GaugeStyle::Linear` / `GaugeStyle::LinearCapacity`) realizing as a rounded bar on Skia and native `<meter>` on Web.
- **Interactive controls**:
  - Value stepping (`0%`, `25%`, `50%`, `75%`, `100%`).
  - Range preset toggle between `0..100` (percentage) and `-20..120` (custom thermal bounds in `°C`) with live formatted `value_text` and accessible `label`.
  - Tint presets (`Ocean`, `Emerald`, `Amber`, and `Inherited` with `tint: None` inheriting ancestor `Typography::color`).
  - Capacity variant toggle (`Standard` vs `Capacity`).
- **Desktop Skia & Web DOM targets**:
  - Desktop Skia binary (`gauge-showcase`): launches an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `GaugeSkiaSystem`, or verifies cropped linear and circular gauge pixels headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `GaugeWebSystem` into [`web/index.html`](./web/index.html).

## Build, Run & Verify

```bash
# Rust tests (cropped Skia linear & circular pixel fill verification across 0%/50%/100%, tints, and inherited color)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gauge/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gauge/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (verifies bare-backend non-vacuity, 0%/50%/100% fill-region pixels, Amber tint & inherited gold channels, thermal -20..120 range switch, and Capacity style toggle)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gauge/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/gauge/example/Cargo.toml

# Web / wasm32-unknown-unknown compile & clippy check (WebBackend + GaugeWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/gauge/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/gauge/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & <meter>/SVG ring DOM verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/gauge/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
