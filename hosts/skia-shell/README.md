# Native View Engine — Skia Desktop Shell (`hosts/skia-shell`)

Cross-platform desktop host (`nativeview-skia-shell`) that loads any compiled NV `cdylib` (`nv_get_interface`), drives `nativeview-backend-skia` (`DisplayList` + Flexbox + `CosmicTextEngine`), and presents into a live `winit` window with hardware GPU swapchain support (`skia-metal`, `skia-vulkan`, `skia-d3d`) and automatic zero-C++ `softbuffer` fallback.

## Features

- **Pure Library / Host Split**: Mirrors `packages/backends/web` + `hosts/web-shell` — all `winit`, `softbuffer`, and WebSocket hot-reload host logic lives here while `packages/backends/skia` remains a pure rendering backend library.
- **2-Tier Hot Reload (`nv dev`)**: Connects to `ws://127.0.0.1:8089` (configurable via `--ws <url>` or disabled via `--no-ws`) to show edits of the source without a build, and to load a new `cdylib` with the state of the app.
- **Frame-0 `frame0.nv02` Pre-Warm**: Pass `--frame0 <path.nv02>` to pre-warm a cold `NodeStore` + live Taffy layout from an `NV02` keyframe before `dlopen` and atomically refresh it on exit. A frame of another build, window size, theme, text size, language or `--prop` set is not shown.
- **Headless Screenshot Capture**: Pass `--screenshot <out.ppm> [--width W] [--height H] [--scale S]` to render headlessly without a display server and write a binary `P6` PPM image.
- **Hardware GPU Swapchains**: Skia CPU raster is always compiled; forward `--features skia-metal`, `--features skia-vulkan`, or `--features skia-d3d` directly to `nativeview-backend-skia`.

## Build & Run

```bash
# Build an example app cdylib
cargo build -p nativeview-example-kitchen-sink

# Launch the Skia desktop shell (zero-C++ softbuffer default)
cargo run -p nativeview-skia-shell -- \
  target/debug/libnativeview_example_kitchen_sink.dylib --no-ws

# Launch with Frame-0 NV02 keyframe pre-warm + atomic refresh on exit
cargo run -p nativeview-skia-shell -- \
  target/debug/libnativeview_example_kitchen_sink.dylib \
  --no-ws --frame0 /tmp/kitchen-sink.nv02

# Headless PPM screenshot capture
cargo run -p nativeview-skia-shell -- \
  target/debug/libnativeview_example_kitchen_sink.dylib \
  --no-ws --width 1280 --height 800 --scale 2.0 --screenshot /tmp/kitchen-sink.ppm

# Build with Apple Metal hardware GPU swapchain (macOS)
FORCE_SKIA_BINARIES_DOWNLOAD=1 cargo check -p nativeview-skia-shell --features skia-metal

# Run unit tests
cargo test -p nativeview-backend-skia -p nativeview-skia-shell
```
