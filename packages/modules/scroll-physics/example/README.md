# `nativeview-example-scroll-physics-showcase`

Standalone interactive scroll-physics showcase colocated inside `packages/modules/scroll-physics/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-scroll-physics` (`PlatformScrollPhysics`, `ScrollPhysicsProfile`, `ComposedScrollBehavior`, `RubberBandBoundary`, `ClampBoundary`, `PageSnap`, `FixedExtentSnap`, `DetentSnap`, `rubber_band_forward`, `ScrollPhysics` table overrides, and `install_platform_scroll_physics`).

## What It Exercises

- **4 platform profiles (`ScrollPhysicsProfile` & `PlatformScrollPhysics`)**:
  - `Apple` — `RubberBandBoundary`, exponential decay (`DecaySpec::apple()`), smooth wheel, `SpringReturn::apple()`
  - `Android` — `ClampBoundary`, Android decay (`DecaySpec::android()`), smooth wheel, `SpringReturn::standard()`
  - `Windows` — `ClampBoundary`, desktop decay, `SmoothWheel` (`48 pt/line`), `SpringReturn::standard()`
  - `Linux` — `ClampBoundary`, desktop decay, `InstantWheel` (`40 pt/line`), `SpringReturn::standard()`
- **4 snap policies (`ComposedScrollBehavior::with_snap`)**:
  - `Free` (`FreeScroll`)
  - `PageSnap` (`200 pt` viewport extent)
  - `FixedExtentSnap` (`72 pt` row spacing)
  - `DetentSnap` (`[0, 180, 420]`)
- **Live solver simulation**:
  - `Fling Down +1200`, `Fling Up -1200`, `Overscroll Pull +160`, `Wheel +3L`, and `Reset` drive real `ComposedScrollBehavior` + `PooledScrollPhysics` (`ScrollPhysicsEngine::step`) and `rubber_band_forward` evaluations.
  - Displays settled scroll offset, overscroll stretch, snapped detent target, frame step count, track/detent indicator, and 12-sample velocity trajectory bars.
- **Live scrollable `Scroll` card with `nv.scroll_physics` overrides**:
  - 12 rows (`72 pt` each, `864 pt` content in a `200 pt` viewport, `664 pt` max offset) with a reactive `ScrollPhysics` sparse table row updated whenever the active profile or snap policy changes.
  - Desktop Skia surfaces install platform physics via `install_platform_scroll_physics`.
- **Desktop Skia and Web WASM targets**:
  - Desktop Skia binary (`scroll-physics-showcase`): opens an interactive window or runs CPU-Skia pixel verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts into [`web/index.html`](./web/index.html) via `start_scroll_physics_showcase("app")`.

## Build, Run & Verify

```bash
# Rust tests (solver invariants + CPU-Skia pixel and live scroll-chain verification)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/scroll-physics/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/scroll-physics/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/scroll-physics/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/scroll-physics/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/scroll-physics/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/scroll-physics/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
