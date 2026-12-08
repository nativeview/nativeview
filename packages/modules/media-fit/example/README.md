# `nativeview-example-media-fit-showcase`

Standalone interactive showcase for `nativeview-media-fit` across Skia desktop, Web/WASM, macOS SwiftUI, and Android Views, rendering the computed destination rectangle and source crop window live through `nv.canvas` (`CanvasSkiaSystem` / `CanvasWebSystem`), SwiftUI, and Android `Canvas` (`MediaFitPlacement`).

## What It Exercises

- All five `ImageFit` modes (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`) alongside `ImageFit::parse` round-trip validation and `WordEnum` discriminant readouts.
- Source aspect-ratio presets (`Landscape 16:9 640x360`, `Portrait 9:16 360x640`, `Square 1:1 400x400`, and `Small 120x80` to contrast `ScaleDown` against `Contain` and `None`) and container presets (`Wide 340x192`, `Square 240x240`, `Tall 180x248`).
- Anchor / focal-point alignment (`TopLeft`, `Center`, `TopRight`, `BottomLeft`, `BottomRight`, and custom `Focal (75,25)`), where `Center` matches `compute_placement` and `unclipped_image_dest_rect` bit-for-bit and non-center anchors shift the destination rect inside letterboxed viewports or shift the source crop window under `Cover` / oversized `None`.
- Decoded texture downscaling (`compute_scaled_dimensions` and `compute_placement_scaled` with `Full`, `256px`, and `128px` edge caps) and resampling filter resolution (`ImageSampling`, `compute_matrix_sampling_flags`, and `resolve_sampling_mode` -> `ResolvedSampling`).
- Live visual calibration pattern (four distinct quadrant fills, corner markers, coordinate grid, aspect-sensitive circle, and focal crosshair) paired with a live source-crop preview map and exact `src_rect` / `dst_rect` / scale / invariant telemetry.

## Running

### Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/media-fit/example/Cargo.toml
```

### Headless CPU-Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/media-fit/example/Cargo.toml -- --headless-smoke --screenshot /tmp/nv-media-fit-showcase.png
```

### Unit Tests

```bash
cargo test --manifest-path packages/modules/media-fit/example/Cargo.toml
```

### Live Headless Chrome Browser Test (`wasm32`)

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/media-fit/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

### Standalone macOS SwiftUI Showcase

```bash
cd packages/modules/media-fit/example/macos
swift test
swift run MediaFitShowcaseApp
```

### Standalone Android Views Showcase (Robolectric Native + APK)

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon \
  :nativeview-media-fit-example-android:testDebugUnitTest \
  :nativeview-media-fit-example-android:assembleDebug
```
