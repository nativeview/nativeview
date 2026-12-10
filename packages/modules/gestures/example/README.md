# Gesture Lab (`nativeview-gestures` example)

A standalone app built with `view!`, `nativeview-ui` and the `view` API of
[`nativeview-gestures`](../README.md). It has four panels:

| Panel | Gestures | Try |
| :--- | :--- | :--- |
| Transform canvas | `Gesture::simultaneous3(pinch, rotate, pan)` as a `simultaneous_gesture`, `Gesture::exclusive(double_tap, tap)` as a `gesture` | Pinch or rotate with two fingers or a trackpad, drag to move the art, double tap to reset it, tap once to show or hide the HUD. |
| Swipe to dismiss in a scroll view | Per card: `Gesture::pan().active_offset_x(-12.0..=12.0).fail_offset_y(-6.0..=6.0)` together with `Gesture::swipe(SwipeDirection::LEFT \| SwipeDirection::RIGHT)` | Drag the list vertically to scroll it. Drag a card sideways past 110 dp, or flick it, to dismiss it. **Reset list** brings the cards back. |
| Long press, then drag to reorder | `Gesture::sequenced(long_press().min_duration_ms(350), pan())` with `on_finalize` | Hold a row until it lifts, then drag it up or down without lifting the finger. |
| Manual and custom recognizers | `Gesture::manual()` and `TwoFingerTapRecognizer` on the pad, `EdgeSwipeRecognizer` on the strip along the window's left edge | Drag on the pad: the app activates the recognizer after 60 dp, or when a second finger lands. Tap the pad with two fingers. Drag inwards from the left edge. |

The log at the bottom of the last panel lists the last eight transitions of every recognizer in
the app (`source · recognizer · phase · contacts · velocity`); consecutive `Update` events of one
recognizer collapse into one row (`Update ×12`).

The app follows the light or dark appearance the host reports (`ThemeProvider(config: ThemeConfig::new(AppBrand::Default))`); the web host does not report `prefers-color-scheme` to the app, so the web page is always light.

`src/state.rs` holds the rules the panels apply (transform composition, dismiss threshold,
reorder slots, the log). The panels are in `src/panels/`.

## Where recognition runs

- **Skia desktop** (`desktop.rs`) installs `RuntimeGestureEngine` on each Skia backend through
  `DesktopHostBridge::configure_backend`. **Web** (`web_mount.rs`) registers `WebGestureSystem`.
  On both, the engine runs in the host scene: deadlines (the long press, the double-tap window) fire
  on the frame clock, and gestures arbitrate with scrolling.
- **macOS AppKit, iOS, Android and Flutter** load the app library (`nv_get_interface`) into
  `libnv_runtime`, which has no gesture engine. There, the app's surface recognizes the gestures
  itself from the pointer and trackpad events its gesture nodes receive. In this mode a deadline
  runs only when the next pointer sample reaches a gesture node (a single tap on the canvas
  toggles the HUD on the next touch or hover; a row lifts once the finger moves after 350 ms),
  gestures do not arbitrate with host scrolling, and the left-edge swipe is not recognized
  (`libnv_runtime` does not report the surface size to the app, so the edge recognizer has no
  edge).
- **Rendering on Apple hosts**: AppKit and UIKit do not paint authored transforms
  (`TypedStyle::translate` / `scale` / `rotate`) or gradient backgrounds yet, so on macOS and
  iOS the art does not move (the readouts do) and the reorder rows draw on top of each other.

See *Composable Multi-Touch Gesture Recognizers* in [docs/BACKLOG.md](../../../../docs/BACKLOG.md).

## Run

### Skia desktop

```bash
# Window
cargo run --manifest-path packages/modules/gestures/example/Cargo.toml

# First frame as a PNG (CPU Skia, no window)
cargo run --manifest-path packages/modules/gestures/example/Cargo.toml -- --screenshot /tmp/gesture-lab.png
```

### Web

```bash
cargo build --manifest-path packages/modules/gestures/example/Cargo.toml \
  --lib --target wasm32-unknown-unknown --features web
wasm-bindgen --target web --out-dir packages/modules/gestures/example/web/pkg \
  packages/modules/gestures/example/target/wasm32-unknown-unknown/debug/nativeview_gestures_showcase.wasm
```

Serve `packages/modules/gestures/example/web/` with any static HTTP server and open
`index.html`. The page gives the mount element a flex column, so the app's full-height scroll
view fits the window.

### macOS AppKit, iOS Simulator, Android

`cargo nv` builds the app library and a host shell from `nativeview.toml`:

```bash
cargo nv build packages/modules/gestures/example --shell macos   # target/nv-apps/.../NvGestureLab.app
cargo nv build packages/modules/gestures/example -t ios-sim
cargo nv build packages/modules/gestures/example -t android
```

Install the iOS bundle with `xcrun simctl install booted target/nv-apps/nativeview_gestures_showcase/ios-sim/NvGestureLab.app`
and the Android APK the build prints with `adb install -r <apk>`.

### Flutter

`flutter/` paints the app with `nativeview_flutter` (`NvCanvasView`) on `libnv_runtime`; Flutter
forwards pointer, touch and trackpad pan/zoom events and the app's Rust recognizers handle them.
It loads `NV_RUNTIME_LIB` and `NV_GESTURES_SHOWCASE_LIB`, or the libraries in
`target/debug` and `packages/modules/gestures/example/target/debug`:

```bash
cargo build -p nativeview-runtime-cdylib
cargo build --manifest-path packages/modules/gestures/example/Cargo.toml --lib
(cd packages/modules/gestures/example/flutter && flutter pub get && flutter analyze && flutter test)
```

## Tests

```bash
# Headless: every panel driven by raw touch and trackpad samples, with the engine in the scene
# and with surface recognition; CPU Skia render (writes gestures-showcase.png to
# target/tmp/)
cargo test --manifest-path packages/modules/gestures/example/Cargo.toml

# Headless Chrome: DOM pointer and ctrl + wheel events through WebGestureSystem
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/gestures/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

# Headless Chrome with trusted CDP mouse, touch and ctrl + wheel input on the built page
# (build web/pkg first); writes screenshots to the given directory
node packages/modules/gestures/example/web/e2e.mjs /tmp/gesture-lab-shots
```
