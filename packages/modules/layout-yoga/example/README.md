# `nativeview-example-layout-yoga-showcase`

Standalone Skia desktop layout parity comparator under `packages/modules/layout-yoga/example/`. It builds shared `NodeStore` scenes and runs them through both `TaffyStoreLayout` and `YogaLayoutEngine`, displaying side-by-side layout geometry and per-node `LayoutRect` deltas (`max_delta_px`).

When compiled without React Native Yoga sources (`RN_REACT_COMMON_DIR` unset and no cached Yoga checkout, or `NV_DISABLE_YOGA=1`), the showcase compiles and runs cleanly, displaying `YogaUnavailableError` in the Yoga pane while keeping the Taffy preview and interactive preset controls active.

## Presets

- **Flex Row/Wrap** — wrapping row container with distinct `row_gap` and `column_gap`, `align_content`, `align_self`, `BoxSizing::ContentBox`, `border_width`, and `flex_grow`.
- **RTL + SafeArea** — inherited `Direction::Rtl`, logical inline padding (`padding_inline_logical`), and physical safe-area insets (`padding_phys_left` / `padding_phys_right`).
- **Aspect + Clamps** — `aspect_ratio` sizing combined with percentage widths, `min_width`/`max_width`, and `min_height`/`max_height` clamps.
- **Scroll & Absolute** — vertical `Scroll` container preserving child intrinsic height alongside `Position::Absolute` corner overlays.

Each preset can also be toggled between `1x` and `2x` viewport scale factor to compare pixel-grid rounding.

## Build, Run & Verify

```bash
# Unit tests + headless CPU-Skia verification (auto-uses cached Yoga when present)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/layout-yoga/example/Cargo.toml

# Verify with explicit React Native Yoga sources
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 RN_REACT_COMMON_DIR=/path/to/ReactCommon \
  cargo test --manifest-path packages/modules/layout-yoga/example/Cargo.toml

# Verify fallback behavior when Yoga is disabled
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 NV_DISABLE_YOGA=1 \
  cargo test --manifest-path packages/modules/layout-yoga/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/layout-yoga/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless CPU-Skia smoke test with optional PNG screenshot
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/layout-yoga/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-layout-yoga-showcase.png

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/layout-yoga/example/Cargo.toml
```
