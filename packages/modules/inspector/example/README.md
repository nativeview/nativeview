# `nativeview-example-inspector-showcase`

Standalone interactive visual layout inspector showcase colocated inside `packages/modules/inspector/example/`, exercising `nativeview-inspector`, `nativeview-inspector-skia`, and `nativeview-inspector-web` across Skia desktop and Web/WASM.

## What It Exercises

- **Interactive `InspectorFlags` toolbar**:
  - Toggles all 5 flags (`BOX_MODEL`, `PAINT_FLASHES`, `STACKING_BADGES`, `LAYOUT_WARNINGS`, `PICKER_MODE`), plus `All` and `Off` presets.
  - Synchronizes flag changes directly to `SkiaInspector` (`DebugOverlayHost` / `PaintLayer`) on Skia desktop and `WebInspectorState` (`DomOverlayLayer`) on Web/WASM.
- **Inspectable sample layout stage**:
  - `sample-box-card`: explicit asymmetric margins (`12/10/8/14`), `4 px` border, and `14/18` padding with nested flex children.
  - `sample-stacking-card`: `position: relative`, `z-index: 4`, and `opacity: 0.95` establishing a real stacking context (`SC z=4`).
  - `sample-overflow-card`: `overflow: hidden` with a fixed height and oversized non-shrinking child triggering `LayoutWarningFlags::OVERFLOW_CLIP` (`!CLIP`).
  - `sample-churn-card`: mutates layout padding and paint fills on `Trigger Churn`, incrementing `InspectorHeatTracker` recomposition counters and lighting up paint-flash borders.
- **Live telemetry panel**:
  - Displays active `InspectorFlags`, selected node `InspectorNodeSnapshot` border bounds, `CompactEdges` margin/border/padding breakdown, stacking-context status, `LayoutWarningFlags`, and `InspectorHeatTracker` churn/flash counts.
- **Desktop Skia (`src/desktop.rs`) & Web/WASM (`src/web.rs`)**:
  - Desktop binary (`inspector-showcase`): runs an interactive Skia window with `SkiaInspectorOverlay` (`F12` / `Cmd+Shift+I`) or deterministic CPU-Skia verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web/WASM (`--features web`): mounts into [`web/index.html`](./web/index.html) via `start_inspector_showcase("app")`, installing `nativeview-inspector-web` through `ReactiveWebApp::with_backend_setup` so the `DomOverlayLayer` persists across `replace_backend_with_viewport`.

## Build, Run & Verify

```bash
# Rust tests (pure-spec state + CPU-Skia overlay pixel divergence, box edges, warnings, and heat)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/inspector/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/inspector/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/inspector/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-inspector-showcase.png

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/inspector/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/inspector/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/inspector/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
