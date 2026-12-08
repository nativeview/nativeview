# `nativeview-example-adaptive-paint-showcase`

Standalone interactive showcase for `nativeview-adaptive-paint` across Skia desktop, Web/WASM, macOS SwiftUI, and Android Views.

## What It Exercises

- `AdaptiveColor::system(SystemColor::...)`, `AdaptiveColor::system_with_fallbacks(...)`, `AdaptiveColor::pair(light, dark)`, `AdaptiveColor::pair_with_tone(light, dark, tone)`, and `AdaptiveColor::fixed(...)`.
- `TypedStyleAdaptiveExt` (`.bg_adaptive(...)`, `.color_adaptive(...)`, `.border_adaptive(...)`, `.border_color_adaptive(...)`) and `AdaptiveNodeExt` (`bg_adaptive`, `color_adaptive`, `border_color_adaptive`, plus standalone `adaptive_bg`, `adaptive_color`, `adaptive_border_color` modifiers).
- All six `SemanticTone` variants (`Default`, `Emphasis`, `Good`, `Warning`, `Attention`, `Accent`).
- Interactive Light and Dark color-scheme preview demonstrating the 3-tier precedence order (`*_system != SystemColor::None` > `dark_*` custom pair > fixed RGBA).
- Live `NodeStore` sparse-row inspection (`store.row_owners::<AdaptivePaint>().len()`, 16-byte sparse `nv.adaptive_paint` rows on adaptive cards, and 0 `AdaptivePaint` rows on the fixed-RGBA control card).
- Interactive swatch gallery of 10 `SystemColor` roles (`SurfaceBase`, `SurfaceElevated`, `SurfaceSubtle`, `LabelPrimary`, `LabelSecondary`, `BorderSubtle`, `Accent`, `Success`, `Warning`, `Danger`), a custom Light/Dark brand pair card, and a fixed-RGBA control card.

## Running

### Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/adaptive-paint/example/Cargo.toml
```

### Headless CPU-Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/adaptive-paint/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-adaptive-paint-showcase.png
```

### Unit Tests

```bash
cargo test --manifest-path packages/modules/adaptive-paint/example/Cargo.toml
```

### Live Headless Chrome Browser Test (`wasm32`)

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/adaptive-paint/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### macOS SwiftUI Showcase

```bash
swift test --package-path packages/modules/adaptive-paint/example/macos
```

### Android Views Showcase (Zero-AndroidX)

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon \
  :nativeview-adaptive-paint-example-android:testDebugUnitTest \
  :nativeview-adaptive-paint-example-android:assembleDebug
```
