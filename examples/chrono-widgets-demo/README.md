# Experimental `.chrono-timeline` Full NativeView Widgets Demo

Opt-in experimental demo compiling full `native-view-engine` (`view!`, `TypedStyle`, Taffy Flexbox, `nv.motion` `@keyframes`, `nv.chrono.effect`, `nv.gauge`, `nv.progress`, `nv.canvas`, `nv.widget.action`, `nv.link`) apps directly into Apple `0xD1561A71` `.chrono-timeline` archives for SpringBoard's `_ArchivedViewHost`.

> **Experimental / Non-App-Store:** Uses private WidgetKit/Foundation staging-fd interception (`NativeViewWidgetsChronoExperimentalApple`, gated behind `-DNV_WIDGETS_CHRONO_EXPERIMENTAL`). Not linked by `NativeViewWidgetsProviderApple` or `NativeViewWidgetsHostApple`.

## Widgets Included

1. **`holo_studio` (`systemMedium`)**: Full NativeView Flexbox card with a 3D `CATransform3D` `m34` levitating holographic pass (`Effect tag 22` + infinite `OffsetAnimation` tag 11), interactive `Mint Edition +1` and `Pass / Metrics` tab buttons (`ArchivableButtonAppIntentModifier`), and a live metrics tab (`Gauge` + `Progress` + `Canvas`).
2. **`live_glass` (`systemSmall`)**: Live `CABackdropLayer` refraction (`Content tag 11`) + `VariableBlurStyle` alpha-masked progressive blur (`Filter tag 18`) over drifting orbs + interactive `Refract` button.
3. **`metaballs` (`systemSmall`)**: Real-time liquid metaballs (`CompositingGroup` + Gaussian blur + `AlphaThreshold` `Filter tag 21`) over oscillating circles + interactive palette button.

## Running on iOS Simulator

### 1. Build & install `.app` + `.appex`

```bash
./examples/chrono-widgets-demo/ios/build-simulator.sh
xcrun simctl install booted examples/chrono-widgets-demo/ios/build/NvChronoWidgetsDemo.app
xcrun simctl launch booted io.github.nativeview.chrono-widgets-demo
```

### 2. Delivery modes

- **On-Device Rust (default)**: The `.appex` calls `nv_chrono_demo_splice` directly in-process inside the staging-fd close hook.
- **Server-Driven Streaming**: Start the localhost compiler server and switch the app's segmented control to **Server Streaming**:

```bash
cargo run --manifest-path examples/chrono-widgets-demo/Cargo.toml --bin chrono-widgets-server -- 18787
```

The `.appex` posts the `Color.clear` staging archive to `http://127.0.0.1:18787/compile` and writes the server-compiled `0xD1561A71` archive directly into `chronod`'s file descriptor.
