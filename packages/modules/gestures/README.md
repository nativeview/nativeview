# nativeview-gestures

Composable touch, pen, mouse and trackpad gestures for Native View Engine.

You describe a node's gestures as a tree of recognizers, compile it into the node's `nv.gesture`
row, and install the engine on the scene. The engine recognizes the gestures from the raw pointer
and trackpad samples the host already sends and emits one `NV_TABLE_GESTURE` event per
recognizer transition.

```rust
use nativeview_gestures::{GestureSpec, NodeGestures, OffsetRange, PanConfig, PinchConfig, RotateConfig, TapConfig};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

// A photo: double tap resets, single tap waits for the double-tap window, and pinch,
// rotation and pan run together.
let photo = NodeGestures::new()
    .gesture(GestureSpec::exclusive([
        GestureSpec::tap(TapConfig::new().count(2)),
        GestureSpec::tap(TapConfig::new()),
    ]))
    .simultaneous_gesture(GestureSpec::simultaneous([
        GestureSpec::pinch(PinchConfig::new()),
        GestureSpec::rotate(RotateConfig::new()),
        GestureSpec::pan(PanConfig::free()),
    ]))
    .compile()
    .unwrap();

// A list row: activates after 12 dp horizontally, gives up after 6 dp vertically, so the
// surrounding vertical scroll view keeps scrolling.
let row = NodeGestures::new()
    .gesture(PanConfig::new()
        .active_offset_x(OffsetRange::symmetric(12.0))
        .fail_offset_y(OffsetRange::symmetric(6.0)))
    .compile()
    .unwrap();

let mut store = NodeStore::new();
let mut tx = store.tx();
let (photo_node, row_node) = (tx.create(), tx.create());
tx.set_children(NodeId::ROOT, &[photo_node, row_node]);
photo.write(&mut tx, photo_node);
row.write(&mut tx, row_node);
tx.commit_into(&mut ChangeSet::default());
```

With the `layout` feature, `install_gestures(&mut scene)` puts a `RuntimeGestureEngine` on a
`LaidOutScene` and returns the queue for app-driven commands. Read the events back with
`GestureEvent::decode`; the slot (`ValidatedEvent::gesture_slot`) is the recognizer's index in
the order the spec lists them.

## Recognizers

| Recognizer | Configuration | Recognized when |
| :--- | :--- | :--- |
| `TapConfig` | `count`, `max_duration_ms`, `max_delay_ms`, `max_distance_dp`, `max_spacing_dp` | every contact lifts within the slop and time limit; a multi tap waits up to the double-tap window for each next tap |
| `LongPressConfig` | `min_duration_ms`, `max_distance_dp` | the contacts stay within the slop for the hold time; active until they lift |
| `PanConfig` | `active_offset_x/y`, `fail_offset_x/y`, `min_distance_dp`, `activate_after_long_press_ms`, `manual_activation`; presets `free()`, `horizontal()`, `vertical()` | the centroid leaves an active range (or travels the minimum distance) before leaving a fail range |
| `SwipeConfig` | `directions`, `min_velocity_dp_s`, `min_distance_dp`, `max_duration_ms` | on release, fast and far enough in an allowed direction |
| `PinchConfig` | `min_span_dp`, `scale_slop`, `allow_trackpad` | two or more contacts change their spread, or a trackpad `Magnify` stream |
| `RotateConfig` | `min_span_dp`, `rotation_slop_rad`, `allow_trackpad` | two or more contacts turn, or a trackpad `Rotate` stream |
| `ManualConfig` | pointer filter | begins on the first contact; the app activates / ends / fails it with `GestureStateManager` commands |
| `CustomConfig` | registered `RecognizerKindId` + four parameter words | whatever the registered `GestureRecognizer` decides |

Every recognizer except pinch and rotation takes a pointer filter (`pointer_kinds`, `buttons`,
`min_pointers`, `max_pointers`). A `0` threshold uses the live OS setting (`NvGestureSettings`:
touch slop 8 dp, mouse drag slop 4 px, long press 500 ms, double tap 300 ms unless the host
reports other values).

Each recognizer follows one state machine: `Undetermined → Began → Active → End`, or `Failed`
before activating / `Cancelled` after. Every recognizer that reported `Began` later reports
exactly one of `End`, `Failed` or `Cancelled`, so press and drag visuals can always be reset.

## Composition and priority

- `GestureSpec::simultaneous`: every child may be active at once.
- `GestureSpec::exclusive`: left-to-right priority; a later child activates only after every
  earlier one failed.
- `GestureSpec::race`: the first child to activate wins.
- `GestureSpec::sequenced`: each child begins only after the previous one activated (or, for a
  tap or swipe, completed), on the contacts that are still down.

Across nodes, the innermost node wins by default. `NodeGestures::high_priority_gesture` makes
descendants wait until the gesture fails, and `simultaneous_gesture` lets it run alongside
gestures of other nodes. A `GestureHandle` names a gesture so another node can declare
`simultaneous_with`, `require_to_fail` or `blocks` against it.

The engine also arbitrates with the scene's own gestures: an activated pan, pinch, rotation or
long press takes its contacts from the app (`pointercancel`), a pinch or rotation stops a pending
scroll, a long press cancels the long-press context menu, and a scroll or context menu that wins
first cancels the gestures using that contact.

## Custom recognizers

Implement `GestureRecognizer` and register it on the engine
(`GestureEngineState::registry_mut().register(factory)`). The registry creates a fixed number of
recognizer objects per kind up front, so recognition never allocates. Two recognizers ship
registered: `EdgeSwipeRecognizer` (a drag starting at a surface edge) and
`TwoFingerTapRecognizer`.

## Cost

Nodes without gestures carry no `nv.gesture` row. Recognition runs in fixed-capacity pools
(8 gesture nodes, 32 recognizers, 10 contacts) and allocates nothing once warm; an idle engine
requests no frames. Run the benchmarks with `cargo bench -p nativeview-gestures`.
