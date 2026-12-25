<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-gestures-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-gestures-web.svg)](https://crates.io/crates/nativeview-gestures-web)
[![docs.rs](https://docs.rs/nativeview-gestures-web/badge.svg)](https://docs.rs/nativeview-gestures-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-gestures-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/gestures/web)

Web leaf of [`nativeview_gestures`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/): [`WebGestureSystem`](https://docs.rs/nativeview-gestures-web/latest/nativeview_gestures_web/?search=WebGestureSystem) runs the same
[`GestureEngineState`](https://docs.rs/nativeview-gestures-web/latest/nativeview_gestures_web/?search=GestureEngineState) the native hosts run, fed from browser input.

- **`touch-action`**: every gesture node gets the CSS `touch-action` its gestures derive
  ([`nativeview_gestures::derived_touch_action`](https://docs.rs/nativeview-gestures/latest/nativeview_gestures/?search=derived_touch_action)) unless it sets
  `Interaction::touch_action` itself, so the browser keeps scrolling what the gestures do not
  claim and delivers the rest as pointer events.
- **Input**: W3C pointer events, `wheel` with `ctrlKey` (trackpad pinch in Chrome, Edge and
  Firefox) and Safari's `gesturestart` / `gesturechange` / `gestureend` become pointer and
  `Magnify` / `Rotate` samples. A ctrl+wheel or Safari pinch over a pinch node calls
  `preventDefault()` synchronously, so the page does not zoom.
- **Output**: recognized gestures are the 64-byte `NV_TABLE_GESTURE` events of every other
  host, queued into the backend's event queue.
- **Idle cost**: without `nv.gesture` rows on the surface, no listener and no timer exists.
  Engine deadlines (long press, double-tap windows) and the end of a wheel pinch share one
  `setTimeout` / `requestAnimationFrame`, armed only while something is due.

```rust
use nativeview_backend_web::WebBackend;

let mut backend = WebBackend::new();
let commands = nativeview_gestures_web::install_gestures_web(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
