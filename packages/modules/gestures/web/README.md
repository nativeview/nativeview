# `nativeview-gestures-web`

Browser leaf of [`nativeview-gestures`](../README.md). It registers one `WebTableSystem` for the
`nv.gesture` table that runs the same `GestureEngineState` as the native hosts and emits the same
64-byte `NV_TABLE_GESTURE` events.

```rust
use nativeview_backend_web::WebBackend;

let mut backend = WebBackend::new();
// The queue takes `GestureStateManager` commands for manual recognizers.
let _commands = nativeview_gestures_web::install_gestures_web(&mut backend);
```

`hosts/web-shell` installs it next to `nativeview-shortcuts-web` (`install_input_systems`).

## What it does in the browser

- **`touch-action`**: each gesture node gets an inline `touch-action` derived from its gestures
  (`derived_touch_action`): `none` for free pans, pinch, rotation and manual recognizers, `pan-y`
  for horizontal pans and swipes, `pan-x` for vertical ones, `manipulation` for taps and long
  presses. A node that sets `Interaction::touch_action` itself, or whose gestures were compiled
  with `manual_touch_action()`, keeps its own value. Removing the gestures removes the value.
- **Pointers**: `pointerdown` on the surface starts a contact; its `pointermove`, `pointerup` and
  `pointercancel` are read on the document, so a mouse drag that leaves the surface still ends.
  Coordinates are relative to the surface's mount root.
- **Trackpad pinch (Chrome, Edge, Firefox)**: these browsers report a pinch as `wheel` events with
  `ctrlKey` set. Over a node with a pinch, each event becomes a `Magnify` sample with scale
  `exp(-deltaY * 0.01)` (line and page `deltaMode` values are converted to pixels first) and the
  event's `preventDefault()` is called, so the page does not zoom. The stream ends 150 ms after
  the last event. A Ctrl + mouse wheel over a pinch node is treated the same way.
- **Trackpad pinch and rotation (Safari)**: `gesturestart` / `gesturechange` / `gestureend` over a
  node with a pinch or rotation become `Magnify` and `Rotate` samples (the cumulative `scale` and
  `rotation` turned into per-event ratios and clockwise radians); the page zoom is prevented.
- **Long press menus**: when a recognizer that owns the long-press gesture activates, the
  browser's `contextmenu` event is prevented until the contact ends.
- **Focus loss**: window `blur` and a hidden page cancel every contact and trackpad stream.

## Browser limits

The browser owns scrolling and the app's own DOM pointer events. When a gesture activates, the
app's own pointer event handlers on the same node keep receiving that contact's events (native hosts
send them a `PointerCancel`), and scrolling is only kept from starting by `touch-action`, which
the browser reads when the contact begins.

## Cost when unused

With no `nv.gesture` rows on a surface, the system has no DOM listener and no timer. Listeners
attach on the first row and detach when the last row is gone and no gesture is still running,
including a gesture that ends on a timer after its row left. `pointerdown` listens in the capture
phase, so a press's gesture events always reach the app ahead of its pointer events. Safari's
`gesturechange` / `gestureend` listen on the document, so a sequence that leaves the surface
still ends. App commands from a manual gesture (`GestureStateManager`) wake the timer even when
they are queued outside a DOM event.
Engine deadlines (long press, double-tap windows) and the end of a wheel pinch share one
`setTimeout` (or `requestAnimationFrame` when a tick is due now), armed only while something is
pending.

## Verification

```bash
cargo test -p nativeview-gestures-web
cargo check --target wasm32-unknown-unknown -p nativeview-gestures-web
cargo bench -p nativeview-gestures-web
```
