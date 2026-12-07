# `nativeview-example-svg-showcase`

Standalone interactive vector SVG showcase colocated inside `packages/modules/svg/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-svg` (`Svg`, `SvgPicture`, `VectorShape`, `FillRule`, `Paint::CurrentColor`, `StrokeCap`/`StrokeJoin`, `parse_svg_path_data`, and RTL `mirror_directional`).

## What It Exercises

- **4 interactive vector scenes**:
  - `Icons & Tint` — layered UI icons combining `Paint::CurrentColor` (full + translucent alpha), SVG elliptical arcs, and fixed-color accents proving `Svg::tint` recolors only `currentColor` paints while `Inherited` (`tint = None`) inherits `Typography::color`.
  - `Bezier & FillRules` — side-by-side `FillRule::EvenOdd` (hollow punched ring) vs `FillRule::NonZero` (solid fill), `CubicTo` / `QuadTo` Bezier ribbons, and all `StrokeCap` (`Round` / `Butt` / `Square`) and `StrokeJoin` (`Round` / `Miter` / `Bevel`) variants.
  - `Transforms & Clip` — 2D-rotated geometric compass diamonds, vector lattice, and an `EvenOdd` aperture lens mask scaling smoothly across `viewBox` zoom presets.
  - `RTL Mirroring` — left-weighted asymmetric directional chevron & progress bars with `Svg::mirror_directional = true` verifying live horizontal mirroring when toggling `Direction::Ltr` ↔ `Direction::Rtl`.
- **Interactive controls**: scene switcher, 4 tint modes (`Ocean`, `Sunset`, `Forest`, `Inherited`), `Direction: LTR / RTL` toggle, and `Zoom` (`75%` / `100%` / `125%`).
- **Desktop Skia & Web Inline SVG targets**:
  - Desktop Skia binary (`svg-showcase`): runs an interactive Skia desktop window via `nativeview-backend-skia-desktop` + `SvgSkiaSystem`, or verifies cropped `<Svg>` interior pixels headlessly via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `SvgWebSystem` into [`web/index.html`](./web/index.html).

## Build, Run & Verify

```bash
# Rust tests (cropped Skia `<Svg>` interior pixel verification across all 4 scenes, tints, RTL flip, and zoom)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/svg/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/svg/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (verifies bare-backend non-vacuity, all 4 scenes, tint, and LTR->RTL flip)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/svg/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/svg/example/Cargo.toml

# Web / wasm32-unknown-unknown compile & clippy check (WebBackend + SvgWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/svg/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Build browser WASM bundle for web/index.html
(cd packages/modules/svg/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test browser mount & inline <svg> DOM verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/svg/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
