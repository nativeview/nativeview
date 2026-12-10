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

## `view!` authoring

With the `view` feature (enabled by the `nativeview` umbrella's `ui` feature), `NodeGestureExt`
attaches gestures with callbacks to `nativeview_view::Node` and `LeafNode`, as builder methods or
as `view!` named arguments:

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_gestures::SwipeDirection;
use nativeview_gestures::view::NodeGestureExt;
use nativeview_reactive::Signal;
use nativeview_view::{view, Node, ReactiveSurface};

let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
    let liked = Signal::new(false);
    let zoom = Signal::new(1.0f32);
    let card = view! {
        Node(
            on_double_tap: move |_| liked.set(true),
            on_pinch: move |e| zoom.set(e.scale),
        ) {}
    };
    // Shorthands with more than one argument are builder calls.
    card.on_swipe(SwipeDirection::LEFT, |e| println!("dismissed at {} dp/s", e.velocity_x))
});
surface.reconcile(FrameId(1));
```

Shorthands: `on_double_tap`, `on_long_press` (fires when the press activates), `on_pan` /
`on_pan_with(PanConfig, f)` (activation, every move, and the end), `on_swipe(directions, f)`,
`on_pinch` and `on_rotate` (activation, every change, and the end; both attach as
`simultaneous_gesture`, so they run together).

Compose with `Gesture`: recognizer constructors (`tap`, `double_tap`, `long_press`, `pan`,
`pan_horizontal`, `pan_vertical`, `swipe`, `pinch`, `rotate`, `manual`, `custom`), their
configuration (`count`, `min_duration_ms`, `active_offset_x`, `fail_offset_y`, `min_pointers`,
... or `config(|c| ...)`), `simultaneous` / `simultaneous3` / `simultaneous_all`, `exclusive` /
`exclusive_all`, `race` / `race_all`, `sequenced`, and the chained `simultaneously_with`,
`exclusively_before`, `sequenced_before`:

```rust
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::Node;

let photo = Node::new()
    .gesture(Gesture::exclusive(
        Gesture::double_tap().on_end(|_| println!("reset zoom")),
        Gesture::tap().on_end(|_| println!("toggle chrome")),
    ))
    .simultaneous_gesture(Gesture::simultaneous3(
        Gesture::pinch().on_update(|e| println!("scale {}", e.scale)),
        Gesture::rotate().on_update(|e| println!("angle {}", e.rotation_rad)),
        Gesture::pan().on_update(|e| println!("offset {} {}", e.translation_x, e.translation_y)),
    ));

// Drag to reorder: hold, then drag on the same finger.
let row = Node::new().gesture(Gesture::sequenced(
    Gesture::long_press().min_duration_ms(350).on_start(|_| println!("lifted")),
    Gesture::pan()
        .on_update(|e| println!("drag {}", e.translation_y))
        .on_finalize(|completed| println!("settle (completed: {completed})")),
));

// Swipe-to-dismiss inside a vertical scroll view.
let card = Node::new().gesture(
    Gesture::pan()
        .active_offset_x(-12.0..=12.0)
        .fail_offset_y(-6.0..=6.0)
        .on_end(|e| println!("release at {} dp/s", e.velocity_x)),
);
# let _ = (photo, row, card);
```

Callbacks follow the state machine: `on_begin`, `on_start` (alias `on_activate`), `on_update`,
`on_end`, `on_cancel`, and `on_finalize(success)`, which runs whenever a recognizer leaves
`Began` / `Active` (`true` after `End`; `false` after `Failed`, `Cancelled`, or the node unmounting
mid-gesture). A callback on a composition runs for every recognizer under it.

`Gesture::manual()` reports contact changes through `on_touches_down`, `on_touches_move`,
`on_touches_up` and `on_touches_cancel`, each with the tracked contacts (`TouchSnapshot`) and a
`GestureStateManager` (`activate`, `fail`, `end`); `on_state` gives every event plus the manager
(a pan with `manual_activation`):

```rust
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::Node;

let knob = Node::new().gesture(
    Gesture::manual()
        .on_touches_move(|touches, manager| {
            if touches.touches().len() == 2 {
                manager.activate();
            }
        })
        .on_touches_up(|_, manager| {
            manager.end();
        }),
);
# let _ = knob;
```

Every gesture modifier of a node merges into the node's one `nv.gesture` row (an implicit race
between them; `simultaneous_gesture` coexists). A gesture added or removed while another one on
the node is running (`.when(...)`) replaces the node's graph: the running one is cancelled and
its `on_finalize(false)` runs. Unless the app set the node's `touch-action` itself (or called
`.manual_touch_action()`), the node gets the minimal one its gestures need
(`derived_touch_action`: a horizontal pan keeps vertical scrolling native, taps only disable
double-tap zoom), restored to `auto` when its last gesture goes.

Where the callbacks come from depends on the host:

- A host scene with the engine (Skia desktop installs it in `skia-shell`; `install_gestures` on
  any `LaidOutScene`; `install_gestures_web` on the web) emits `NV_TABLE_GESTURE` events, which
  the surface dispatches to the callbacks without allocating. Manual commands reach that engine
  through the command queue it publishes for its surface.
- On a host scene without the engine, the surface recognizes the gestures itself from the
  pointer and trackpad events its gesture nodes subscribe to. While a host engine lives on the
  thread (`host_engine_installed`), the surface neither subscribes to those events nor
  recognizes; an app in its own dynamic library, which cannot see that marker, switches this off
  at the first engine event instead. Either way a callback never fires twice. In this mode,
  deadlines (the long press, the double-tap window) run on the host's frame clock: the surface
  registers them with `ReactiveSurface::tick` / `tick_demand`, which every host session
  (`SurfaceRuntime::tick_ex`, Skia `DesktopSession`, `WebAppSession`) calls only on the frames
  they are due (`NvFrameApi` for an app in its own library). Custom
  recognizers see the viewport in the surface's root trait store, which the runtime fills from
  the root `Layout` event it sends on attach and on every viewport change. Recognition does not
  arbitrate with the host's scrolling in this mode.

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
