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

The app follows the system light or dark appearance (`ThemeProvider(config: ThemeConfig::new(AppBrand::Default))`).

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
  gestures do not arbitrate with host scrolling, and the left-edge swipe is not recognized because
  custom recognizers get no surface size. See *Composable Multi-Touch Gesture Recognizers* in
  [docs/BACKLOG.md](../../../../docs/BACKLOG.md).

## Run

### Skia desktop

```bash
# Window
cargo run --manifest-path packages/modules/gestures/example/Cargo.toml

# First frame as a PNG (CPU Skia, no window)
cargo run --manifest-path packages/modules/gestures/example/Cargo.toml -- --screenshot /tmp/gesture-lab.png
```

## Tests

```bash
# Headless: every panel driven by raw touch and trackpad samples, with the engine in the scene
# and with surface recognition; CPU Skia render (writes gestures-showcase.png to
# target/tmp/)
cargo test --manifest-path packages/modules/gestures/example/Cargo.toml
```
