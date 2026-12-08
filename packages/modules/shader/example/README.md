# Shader Showcase Example

Standalone interactive showcase for `nativeview-shader` built with `nativeview-view`, exercising all 5 built-in presets (`MeshGradient`, `AuroraGlow`, `RippleWave`, `NoiseGrain`, `ChromaticGlass`) plus a custom multi-target `ShaderSource` (`SkSL`, `GLSL ES 3.00`, `WGSL`, `MSL`), typed `ShaderUniforms` palettes, `iTime` stepping/animation, and `CornerCurve::Continuous` rounded clipping.

## Desktop (Skia)

```bash
cd packages/modules/shader/example
cargo run --bin shader-showcase
```

Headless CPU verification across all 6 modes (5 presets + custom SkSL):

```bash
cargo run --bin shader-showcase -- --headless-smoke
```

Write a headless PNG screenshot:

```bash
cargo run --bin shader-showcase -- --screenshot /tmp/shader-showcase.png
```

## Web (`wasm32`, WebGL2 / Canvas2D)

### Live Headless Chrome WebGL2 Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/shader/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Build Check

```bash
cd packages/modules/shader/example
cargo check --target wasm32-unknown-unknown --lib --features web
```

Serve `web/index.html` after building the `wasm-bindgen` package into `web/pkg/`.

## Tests

```bash
cd packages/modules/shader/example
cargo test
```
