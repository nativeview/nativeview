# Composable Multi-Touch & Multi-Modal Gesture System

**Status:** Approved design; Slice 0 (core ABI, engine vocabulary, layout seam, host push helpers), Slice 1 (`packages/modules/gestures` engine), Slice 2 (`view!` authoring, `ReactiveSurface` dispatch, skia-shell + umbrella wiring), Slice 3 (`nativeview-gestures-web`), Slice 4 (OS trackpad `Magnify` / `Rotate` forwarding in every native backend) and Slice 5 (`packages/modules/gestures/example` Gesture Lab + live multi-host verification) shipped
**Backlog Item:** [docs/BACKLOG.md](../BACKLOG.md) — *Composable Multi-Touch Gesture Recognizers*
**Related Docs:** [docs/architecture.md](../architecture.md), [docs/design/archive/pluggable-engines.md](./archive/pluggable-engines.md) (§7), [docs/design/archive/declarative-haptics.md](./archive/declarative-haptics.md)

---

## 1. Goals & Non-Goals

### Goals

1. **Deterministic 6-State FSM + Hybrid Arbitration**: Combine Flutter-style competitive per-pointer hit-chain arbitration (for cross-node / `ScrollView` / `ContextMenu` coordination) with React Native Gesture Handler (RNGH v2/v3) + SwiftUI declarative composition (`Simultaneous`, `Exclusive`, `Race`, `Sequenced`), cross-node relations (`GestureHandle`: `simultaneous_with`, `require_to_fail`, `blocks`), and `on_finalize` lifecycle safety.
2. **Full Recognizer Suite + Extensibility**:
   - Built-ins: `Tap` (single/double/multi-tap), `LongPress`, `Pan` (with RNGH `active_offset_x/y`, `fail_offset_x/y`, `activate_after_long_press`, velocity), `Swipe` / `Fling`, `Pinch` (wiring existing `PinchTransformRecognizer` + OS trackpad magnify), `Rotate` (wiring `PinchTransformRecognizer` + OS trackpad rotate), and `Manual` (`GestureStateManager`).
   - Custom recognizer extension seam: zero-alloc `GestureRecognizer` trait with `>= 2` production consumers (`[INV:extension-point-has-consumers]`).
3. **Ergonomic `view!` API**: Both composable `.gesture(Gesture::...)` / `.simultaneous_gesture(...)` / `.high_priority_gesture(...)` AND ergonomic shorthands (`.on_double_tap`, `.on_long_press`, `.on_pan`, `.on_swipe`, `.on_pinch`, `.on_rotate`).
4. **Multi-Modal Parity Across All 10 Platforms**:
   - Touch (1..10 contacts), Pen/Stylus (`NvPointerExt`), Mouse (configurable `PointerKinds` + button mask, OS `mouse_drag_slop_px`), and native desktop **trackpad Magnify & Rotate** (`winit`, AppKit/UIKit, SwiftUI, Web `wheel`+`ctrlKey`/Safari `gesture*`, GTK4, Qt 6, Windows, Flutter).
   - Single-source Rust recognition engine (`wasm32`-clean) shared across Skia, Web, Apple/SwiftUI, Android/Compose, Flutter, GTK4, Qt 6, Windows, and Headless.
5. **Strict Engine Invariants**:
   - Zero core table growth (`[INV:core-tables-minimal-box-set]`, `[INV:interaction-zero-word-growth]`).
   - Zero `NvEvent` size growth (64 B cache-line locked).
   - Zero steady-state heap allocations (`CountingAlloc == 0`) on pointer move / recognition / dispatch.
   - Zero idle frame cost (`TickDemand::Idle` when no long-press or multi-tap window is pending) and zero idle DOM listeners on Web.

### Non-Goals

- Reimplementing gesture recognizers separately in Swift, Kotlin, C++, Dart, or TypeScript (hosts only forward raw pointer + trackpad samples into `NvEvent`).
- Wrapping HammerJS or legacy `TouchEvent` polyfills on Web (W3C Pointer Events + declarative CSS `touch-action` only).
- Replacing `DragDrop` (`nv.drag_drop`) OS file drag-and-drop or `Scroll` (`nv.scroll`) physics (gestures arbitrate cleanly with both).

---

## 2. Architecture Overview

```
OS Hosts (Skia/winit, Apple, SwiftUI, Android, Compose, Flutter, GTK4, Qt6, Windows)
  └─ Raw NvEvent (RAW_POINTER: PointerDown/Move/Up/Cancel + Trackpad Magnify/Rotate)
       │
       ▼
LaidOutScene (packages/core/layout) ──► GestureArenas + GestureEngine seam (packages/core/engine)
  ├─ Built-in Core: Tap, CapturePan, ScrollDrag, ContextMenu (fast-path when uninstalled)
  └─ Installed Engine (packages/modules/gestures):
       Reads sparse `nv.gesture` + `GestureGraphRes` from NodeStore
       Arbitrates vs ScrollDrag / ContextMenu, wires PinchTransformRecognizer + Trackpad
       Emits 64 B `NV_TABLE_GESTURE` NvEvent records -> EventBatchBuf
       │
       ▼
ReactiveSurface (packages/core/view) + NodeGestureExt (packages/modules/gestures)
  ├─ Dispatches `NV_TABLE_GESTURE` -> typed Copy events -> app callbacks
  └─ Stage 3 fallback (ViewGestureRuntime) for bare `libnv_runtime` hosts without Stage 2 engine
       (cooperates via auto-synced `Interaction::touch_action` + dedup stamp, zero double-firing)

Web Host (packages/backends/web + packages/modules/gestures/web)
  └─ WebGestureSystem (WebTableSystem):
       Syncs CSS `touch-action` from `nv.gesture` flags
       Feeds DOM PointerEvents + wheel(ctrlKey) / Safari gesture* into the EXACT SAME Rust GestureEngine
       Drives TickDemand deadlines via coalesced setTimeout/rAF (0 idle timers/listeners)
       Emits identical 64 B `NV_TABLE_GESTURE` NvEvent records -> EventSinks
```

### Layer Placement & Invariant Compliance

| Crate | Responsibility | Invariants Satisfied |
| :--- | :--- | :--- |
| `packages/core/abi` | `InteractionEvent::Magnify = 15`, `InteractionEvent::Rotate = 16`, `NvTrackpadPhase`, `NV_TABLE_GESTURE`, `GestureEventKind` & payload helpers. | `NvEvent == 64 B`, zero new `NvRuntimeApi` functions (`dispatch_events_ex` carries raw trackpad events). |
| `packages/core/host-{cxx,swift,java,dart,ts}` | Thin `push_magnify_raw` / `push_rotate_raw` helpers over `NvEvent`. | Core generated ABI parity (`cargo xtask codegen abi --check`). |
| `packages/core/engine` | `ext/gesture/` vocabulary (no traits): `GestureState` (6-state FSM), `PointerSample`, `TrackpadSample`, `Deadline` / `MultiDeadline` (`TickDemand`, also behind the core long press), `PointerArena::reject_kind`. | `wasm32`-clean, zero heap allocs, zero module dependencies; no `pub trait` under `ext/` without two consumer crates (`[INV:extension-point-has-consumers]`). |
| `packages/core/layout` | `GestureEngine` trait + `GestureEngineCx` (the `ScrollPhysicsEngine` pattern: a scene-hosted engine one module installs), `LaidOutScene::set_gesture_engine`, raw `Magnify`/`Rotate` hit-testing & routing (`resolve_trackpad`), `ScrollDrag`/`ContextMenu` arbitration. | Reuses existing `LaidOutScene::tick_gestures` & `gesture_demand`. |
| `packages/core/runtime` | `RuntimeBuilder::gesture_engine`, `SurfaceRuntime::set_gesture_engine`, raw `Magnify`/`Rotate` forwarding in `prepare_pointer_batch`. | Core never depends on modules. |
| `packages/modules/gestures` | Standalone capability crate (`nv new module gestures`): `nv.gesture` sparse table, `GestureGraphRes` flat resource, full RNGH/SwiftUI recognizers & composition engine, cross-node `GestureHandle` relations, `Manual` / `GestureStateManager`, `view!` `NodeGestureExt`, `runtime` adapter, `web/` `WebGestureSystem` leaf, `benches/`, `example/`. | `[INV:core-tables-minimal-box-set]`, `[INV:module-and-host-boundaries]`, `[INV:backend-submodule-allowlist]`. |
| `packages/backends/*` | Minimal raw OS trackpad `Magnify`/`Rotate` forwarding only (3–25 LOC per backend, staying within LOC ratchets). | `[INV:backend-prod-loc-ratchet]`, `[INV:backend-no-capability-names]`. |

---

## 3. Core ABI Specification (`packages/core/abi`)

### 3.1 Raw Trackpad Input Events (`InteractionEvent`)

Extend `InteractionEvent` (`15` existing variants out of `32` in `EventSet<InteractionEvent>`):

```rust
pub enum InteractionEvent {
    // 0..=14 unchanged
    Magnify = 15, // OS trackpad pinch-zoom sample
    Rotate  = 16, // OS trackpad two-finger rotation sample
}
```

- **Phase enum** (`NvTrackpadPhase`, `#[repr(u8)]`, `#[derive(NvAbi)]`):
  - `Began = 0`, `Changed = 1`, `Ended = 2`, `Cancelled = 3`.
- **Payload layout** (64 B `NvEvent`, `table = NV_TABLE_INTERACTION`, `flags` includes `EventFlags::RAW_POINTER` when untargeted with `node = NodeId::NULL`):
  - `payload[0]`: `x.to_bits()` (cursor/focal X in surface logical dp)
  - `payload[1]`: `y.to_bits()` (cursor/focal Y in surface logical dp)
  - `payload[2]`:
    - `Magnify`: `scale_delta.to_bits()` (strictly positive finite multiplier; `1.0` = no change; e.g., AppKit `1.0 + magnification`, clamped `>= 1e-4`)
    - `Rotate`: `delta_rad.to_bits()` (finite radians, clockwise-positive, matching CSS `rotate()` and `PinchSample::rotation_delta_rad`)
  - `payload[3]`: `phase as u32` (`0..=3`; bits `8..32` must be `0`, validated at ingress)
  - `payload[4..6]`: reserved (`0`, validated at ingress)
- **Ingress validation**: Reject non-finite `x`/`y`/`delta`, `Magnify` with `scale_delta <= 0.0`, invalid phase `> 3`, non-zero reserved words, or `POINTER_EXT` set.

### 3.2 Emitted Gesture Events (`NV_TABLE_GESTURE`)

`NV_TABLE_GESTURE: TableKey = Key64::of("nv.gesture")`. Every emitted gesture transition fits in one 64 B `NvEvent`:

- `event`: `GestureEventKind` (`Tap = 0`, `LongPress = 1`, `Pan = 2`, `Swipe = 3`, `Pinch = 4`, `Rotate = 5`, `StateChange = 6`, `Custom = 7`).
- `payload[0]`: `(slot_index as u32) | ((state as u32) << 16) | ((pointer_count as u32) << 24)`
  - `slot_index: u16` — recognizer index within the node's `GestureGraphRes`
  - `state: u8` — `GestureEventPhase` (`Began=1, Active=2, Update=3, End=4, Failed=5, Cancelled=6`)
  - `pointer_count: u8` — active contact count (`1..=10`)
- `payload[1]`, `payload[2]`: focal / pointer `(x, y)` in surface logical dp (`f32::to_bits`).
- `payload[3..6]` by kind:
  - `Tap`: `[tap_count, pointer_type | (button << 8), 0]`
  - `LongPress`: `[duration_ms, pointer_type, 0]`
  - `Swipe`: `[direction_bits, vx.to_bits(), vy.to_bits()]`
  - `Pan`: `[translation_x.to_bits(), translation_y.to_bits(), pan_flags]` + 16 B inline `NvPanExt { dx, dy, vx, vy }` in `NvEventBatch::bytes` (0 heap allocs)
  - `Pinch`: `[scale.to_bits(), scale_delta.to_bits(), velocity.to_bits()]`
  - `Rotate`: `[rotation_rad.to_bits(), rotation_delta_rad.to_bits(), velocity_rad_s.to_bits()]`
  - `StateChange`: `[old_state | touch_phase << 8, new_state, gesture_handle_id]` + the recognizer's contacts as `NvGestureTouch` records (16 B: `x`, `y`, `pointer_id`, `pointer_type`; at most `NV_GESTURE_MAX_TOUCHES = 16`) in `bytes`. `touch_phase` (`NvGestureTouchPhase`: `None`, `Down`, `Move`, `Up`, `Cancel`) names the contact change behind the event, so a manual recognizer's `on_touches_*` callbacks get the change and every tracked contact wherever the engine runs.
  - `Custom`: `[word0, word1, word2]` (+ optional `bytes` slice)

---

## 4. State Machine, Arbitration & Composition Semantics

### 4.1 Deterministic 6-State FSM (RNGH Model)

Every recognizer instance follows one strict FSM:

```
                   ┌──────────────────────────────┐
                   ▼                              │
Undetermined ──► Began ──► Active ──► End ────────┤ (auto-reset to Undetermined)
                   │          │                   │
                   │          └──► Cancelled ─────┤
                   └─────────────► Failed ────────┘
```

- `on_begin`: fires on `Undetermined → Began` (first qualifying contact down).
- `on_start` / `on_activate`: fires once on `Began → Active` (activation threshold met).
- `on_update`: fires on each pointer/trackpad sample while `Active`.
- `on_end`: fires on `Active → End` (clean completion on release/end).
- `on_cancel`: fires on `Active → Cancelled` (stolen by higher-priority gesture, `ScrollDrag`, OS `pointercancel`, or node detach).
- `on_finalize(success: bool)`: **always** fires when leaving `Began` or `Active` (on `End`, `Failed`, or `Cancelled`) so visual press/drag states and animations never leak.

### 4.2 Composition Algebra (Same-Node Graph)

Compiled into a flat, fixed-capacity array of nodes in `GestureGraphRes` (no recursive `Box` trees on the hot path):

1. **`Gesture::simultaneous(a, b)`** (and `Simultaneous(vec)` / `.simultaneously_with(...)`): Both sub-graphs may enter `Active` concurrently without cancelling each other (e.g., `Pinch` + `Rotate` + `Pan` on a photo or map).
2. **`Gesture::exclusive(first, second)`** (strict left-to-right priority): `second` enters `Began` and buffers completion while `first` is `Began`/`Pending`; `second` activates only after `first` transitions to `Failed` (classic `Exclusive(DoubleTap, Tap)` — single tap waits `double_tap_ms` only when paired with `DoubleTap`; unpaired `Tap` fires with 0 ms delay). If `first` activates, `second` immediately transitions to `Failed`.
3. **`Gesture::race(a, b)`**: All children compete equally; the first child to transition `Began → Active` wins and immediately forces all sibling branches to `Failed`/`Cancelled` (e.g., `Race(Pan, LongPress)`).
4. **`Gesture::sequenced(first, then)`**: `then` stays `Undetermined` until `first` enters `Active` (or `End` for discrete gestures like `Tap`); immediately upon `first` succeeding, `then` enters `Began` on the **same active pointer stream** without requiring finger lift (e.g., `Sequenced(LongPress, Pan)` for drag-to-reorder, or `Sequenced(Tap, Pan)` for one-handed map zoom).

### 4.3 Cross-Node Arbitration & Tree Priority

When a pointer hits a subtree `leaf → ... → root`:

1. **Default Competitive Arena**: Innermost node gets tie-break priority (`rank = 0` at leaf). `ScrollDrag` joins at its `Scroll` ancestor's rank; `ContextMenu` joins at its listener's rank.
2. **Tree Priority Modifiers** (SwiftUI parity):
   - `.gesture(g)` — `TreePriority::Default` (child wins ties over parent).
   - `.high_priority_gesture(g)` — `TreePriority::High` (evaluated before descendant default gestures; winning cancels descendants).
   - `.simultaneous_gesture(g)` — `TreePriority::Simultaneous` (coexists with descendant/ancestor gestures instead of competing exclusively).
3. **Cross-Node External Relations** (RNGH parity):
   - Every gesture builder can mint a lightweight `Copy` `GestureHandle(u32)` (`let scroll_ref = GestureHandle::new();` or `pan.handle()`).
   - `.simultaneous_with(handle)` — allows both gestures on different nodes to activate together.
   - `.require_to_fail(handle)` — delays activation until `handle` transitions to `Failed`.
   - `.blocks(handle)` — forces `handle` to wait/fail while this gesture is `Began` or `Active`.
4. **ScrollDrag Cooperation**:
   - A `Pan` with `active_offset_x([-10.0, 10.0])` and `fail_offset_y([-5.0, 5.0])` inside a vertical `ScrollView`:
     - Moving 5 dp vertically fails `Pan` immediately → `ScrollDrag` wins at slop without lag.
     - Moving 10 dp horizontally activates `Pan` → rejects `ScrollDrag` (no vertical scroll drift).
   - A 2-finger `Pinch` or `Rotate` activating on an ancestor cancels any pending or active `ScrollDrag` cleanly (`ScrollGestureEnd { cancelled: true }`), preventing accidental scroll jumps during zoom.

---

## 5. Built-In Recognizers & Custom Extension Seam

### 5.1 Built-In Recognizers & Key Options

| Recognizer | Key Config (All `Copy`, Defaults from `NvGestureSettings`) | Event Payload (`Copy`, 0-alloc) |
| :--- | :--- | :--- |
| **`Tap`** | `count: u8` (`1` default; `2` = double-tap), `max_duration_ms`, `max_delay_ms` (`double_tap_ms`), `max_distance_dp` (slop), `min_pointers`, `pointer_kinds`, `buttons` | `TapEvent { x, y, tap_count, pointer_type, button, modifiers, timestamp }` |
| **`LongPress`** | `min_duration_ms` (`long_press_ms`), `max_distance_dp` (slop), `min_pointers`, `pointer_kinds`, `buttons` | `LongPressEvent { x, y, duration_ms, phase, pointer_type, modifiers, timestamp }` |
| **`Pan`** | `min_distance_dp` (slop), `active_offset_x/y: OffsetRange`, `fail_offset_x/y: OffsetRange`, `min_pointers..=max_pointers`, `activate_after_long_press_ms: Option<u32>`, `manual_activation: bool`, `pointer_kinds`, `buttons` (plus presets `Pan::horizontal()`, `Pan::vertical()`, `Pan::free()`) | `PanEvent { phase, x, y, translation_x, translation_y, delta_x, delta_y, velocity_x, velocity_y, pointer_count, modifiers, timestamp }` |
| **`Swipe`** (`Fling`) | `directions: SwipeDirection` (`LEFT \| RIGHT \| UP \| DOWN`), `min_velocity_dp_s` (`min_fling_dp_s` or 300 dp/s), `min_distance_dp`, `max_duration_ms`, `min_pointers`, `pointer_kinds` | `SwipeEvent { direction, x, y, velocity_x, velocity_y, pointer_count, modifiers, timestamp }` |
| **`Pinch`** | `min_span_dp`, `scale_slop`, `allow_trackpad: bool` (default `true`) | `PinchEvent { phase, focal_x, focal_y, scale, scale_delta, velocity, pointer_count, is_trackpad, modifiers, timestamp }` |
| **`Rotate`** | `min_span_dp`, `rotation_slop_rad`, `allow_trackpad: bool` (default `true`) | `RotateEvent { phase, focal_x, focal_y, rotation_rad, rotation_delta_rad, velocity_rad_s, pointer_count, is_trackpad, modifiers, timestamp }` |
| **`Manual`** | `pointer_kinds`, `buttons`; callbacks receive `(&TouchSnapshot, &mut GestureStateManager)` (`begin` / `activate` / `fail` / `end`) | `TouchSnapshot` (fixed stack array of up to `MAX_ACTIVE_POINTERS` contacts, 0 allocs) |

### 5.2 Custom Recognizer Trait (`packages/modules/gestures`, Slice 1)

Zero-alloc, fixed-state custom recognizer seam for module authors. It lives in the gestures module, the only crate that calls it: a `pub trait` under `packages/core/engine/src/ext` needs two production consumer crates (`[INV:extension-point-has-consumers]`), and both planned consumers below are in the gestures module (one crate). It moves into core only once a second crate implements it.

```rust
pub struct RecognizerKindId(pub u32); // const xxh64_u32("my_crate.circle_gesture")

pub trait GestureRecognizer: Send {
    fn kind_id(&self) -> RecognizerKindId;
    fn reset(&mut self);
    fn on_pointer_down(&mut self, cx: &mut RecognizerCx<'_>, sample: &PointerSample) -> GestureAction;
    fn on_pointer_move(&mut self, cx: &mut RecognizerCx<'_>, sample: &PointerSample) -> GestureAction;
    fn on_pointer_up(&mut self, cx: &mut RecognizerCx<'_>, sample: &PointerSample) -> GestureAction;
    fn on_pointer_cancel(&mut self, cx: &mut RecognizerCx<'_>, key: PointerKey) -> GestureAction;
    fn on_trackpad(&mut self, _cx: &mut RecognizerCx<'_>, _sample: &TrackpadSample) -> GestureAction {
        GestureAction::None
    }
    fn on_deadline(&mut self, _cx: &mut RecognizerCx<'_>, _now_ms: u64) -> GestureAction {
        GestureAction::None
    }
    fn demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }
}
```

- `GestureAction`: `None | Begin | Activate(CustomPayload) | Update(CustomPayload) | End(CustomPayload) | Fail | Cancel`.
- Planned consumers (both in `packages/modules/gestures`):
  1. `EdgeSwipeRecognizer` (built-in module consumer for screen-edge back navigation / drawer open)
  2. `CircleGestureRecognizer` (or `TwoFingerTapRecognizer`) + showcase example.

### 5.3 Engine Seam (`packages/core/layout/src/scene/pointer/engine.rs`, shipped in Slice 0)

```rust
pub trait GestureEngine: Send {
    fn set_settings(&mut self, settings: NvGestureSettings);
    fn on_pointer(&mut self, cx: &mut GestureEngineCx<'_>, sample: &PointerSample, out: &mut EventBatchBuf);
    fn on_trackpad(&mut self, cx: &mut GestureEngineCx<'_>, sample: &TrackpadSample, out: &mut EventBatchBuf);
    fn tick(&mut self, cx: &mut GestureEngineCx<'_>, now_ms: u64, out: &mut EventBatchBuf);
    fn demand(&self, now_ms: u64) -> TickDemand;
    fn on_core_takeover(&mut self, key: PointerKey, by: Option<CoreRecognizer>);
    fn reset(&mut self);
}
```

- The engine sees every raw sample before the core resolves it (a contact the top-layer modal barrier blocked, and a trackpad sample outside the topmost modal, excepted), with `cx.hit` / `cx.painted`, the live settings and `cx.core_arena(key)` (scroll axes, pending scroll drag / long press, takeover).
- It arbitrates through requests on the context: `request_cancel_scroll()` (pending scroll drags reject, running ones end without momentum), `request_cancel_context_menu(key)` and `request_take_over(key, ts)` (the core arena is dropped, the app gets `pointercancel`). Requests apply before the core resolves the sample, so a takeover on a `Move` past the slop beats the core scroll drag and one on an `Up` suppresses the `Press`; only a `Down`'s requests for the contact it opens wait until the core opened its slot and arena (its cancels apply both before and after). Requests are fixed-capacity (zero allocations) and also work from `tick` and `on_trackpad`.
- `on_core_takeover` reports `Some(ScrollDrag | ContextMenu)` core wins and `None` for host takeovers (drag and drop); a window blur arrives as a `Cancel` sample of `NV_POINTER_ID_ALL`.
- `demand` merges into `LaidOutScene::gesture_demand`; `tick` runs inside `tick_gestures` before the core long-press deadlines, so an engine deadline due in the same frame wins. `LaidOutScene::reset` calls `reset` (every contact and deadline forgotten, no events); a host takeover drops the core arena too, so a pending core long press cannot fire mid-drag.

---

## 6. Declarative Table & `view!` API (`packages/modules/gestures`)

### 6.1 Sparse `nv.gesture` Table & `GestureGraphRes`

```rust
#[derive(NvTable)]
#[nv_table(name = "nv.gesture", storage = "sparse", flags = "publish")]
pub struct GestureTable {
    #[effect(events)]
    pub flags: GestureNodeFlags, // 1 word: bitmask for O(1) touch-action + fast-path skip
    #[effect(events)]
    pub graph: Res<GestureGraphRes>, // 1 word: flat &[u32] compiled recognizer & relation graph
}
```

- **0 bytes** on every node without gestures; **8 bytes** on gesture nodes.
- `GestureNodeFlags` encodes `HAS_TAP | HAS_MULTI_TAP | HAS_LONG_PRESS | HAS_PAN_X | HAS_PAN_Y | HAS_SWIPE_X | HAS_SWIPE_Y | HAS_PINCH | HAS_ROTATE | HAS_MANUAL | HIGH_PRIORITY | SIMULTANEOUS_TREE | AUTO_TOUCH_ACTION`.
- **Automatic `TouchAction` Derivation**: Unless the user explicitly sets `Interaction::touch_action`, `NodeGestureExt` derives minimal non-blocking `TouchAction`:
  - `PAN_X` / `SWIPE_X` only → `TouchAction::PAN_Y` (vertical scrolling stays native!)
  - `PAN_Y` / `SWIPE_Y` only → `TouchAction::PAN_X` (horizontal scrolling stays native!)
  - Free `PAN` (`PAN_X | PAN_Y`) / `PINCH` / `ROTATE` → `TouchAction::NONE`
  - `TAP` / `DOUBLE_TAP` / `LONG_PRESS` only → `TouchAction::MANIPULATION` (disables iOS double-tap browser zoom without blocking scroll!)

### 6.2 `view!` Authoring Ergonomics (`NodeGestureExt`)

Implemented on `nativeview_view::Node` and `LeafNode` (re-exported via `nativeview` umbrella):

```rust
// 1. Shorthand callbacks (zero boilerplate)
view! {
    div(class: "card")
        .on_double_tap(move |ev| toggle_like(ev))
        .on_long_press(move |ev| open_sheet(ev))
        .on_swipe(SwipeDirection::LEFT, move |ev| dismiss(ev.velocity_x))
        .on_pinch(move |ev| zoom.set(base_zoom.get() * ev.scale))
        .on_rotate(move |ev| angle.set(base_angle.get() + ev.rotation_rad))
}

// 2. Composable builder API (RNGH + SwiftUI)
let double_tap = Gesture::tap().count(2).on_end(move |_| reset_zoom());
let single_tap = Gesture::tap().on_end(move |_| toggle_chrome());

let photo_transform = Gesture::simultaneous3(
    Gesture::pinch().on_update(move |e| scale.set(base_scale.get() * e.scale)),
    Gesture::rotate().on_update(move |e| angle.set(base_angle.get() + e.rotation_rad)),
    Gesture::pan().min_pointers(1).on_update(move |e| offset.set((e.translation_x, e.translation_y))),
);

let reorder = Gesture::sequenced(
    Gesture::long_press().min_duration_ms(350).on_activate(move |_| play_haptic()),
    Gesture::pan().on_update(move |e| drag_y.set(e.translation_y)).on_finalize(move |_| settle()),
);

view! {
    div(class: "canvas")
        .gesture(Gesture::exclusive(double_tap, single_tap))
        .simultaneous_gesture(photo_transform)
}

// 3. Asymmetric Pan inside vertical ScrollView (zero scroll fighting)
let swipe_row = Gesture::pan()
    .active_offset_x(-12.0..=12.0)
    .fail_offset_y(-6.0..=6.0)
    .on_update(move |e| row_x.set(e.translation_x))
    .on_end(move |e| spring_settle(e.translation_x, e.velocity_x))
    .on_finalize(move |_| dragging.set(false));
```

---

## 7. All-Platform Input Ingestion & Parity Plan

| Platform / Backend | Multi-Touch Pointers | Desktop Trackpad Magnify & Rotate Source | Notes |
| :--- | :--- | :--- | :--- |
| **Skia Desktop** (`packages/backends/skia-desktop`) | Wired (`winit::Touch`) | **Shipped:** `winit::WindowEvent::PinchGesture { delta, phase, .. }` → `Magnify` (`1.0 + delta`, clamped `>= 1e-4`); `RotationGesture { delta, phase, .. }` → `Rotate` (`-delta.to_radians()`: winit reports counter-clockwise degrees, `NSEvent.rotation`) at the cursor, through `SkiaBackend::resolve_trackpad` | winit emits both gestures on macOS (and iOS) only. |
| **Web** (`packages/backends/web` + `packages/modules/gestures/web`) | Wired (DOM `PointerEvent`: `pointerdown` on the mount root, `pointermove` / `pointerup` / `pointercancel` on the document in the capture phase for contacts that went down on the surface) | **Shipped:** `wheel` with `ctrlKey` → `Magnify` (`exp(-deltaY * 0.01)` after `deltaMode` → px, clamped `1e-4..=1e4`, `preventDefault()` synchronously while the chain has `HAS_PINCH` or a burst runs, 150 ms idle end); Safari `gesturestart` / `gesturechange` / `gestureend` → `Magnify` + `Rotate` (per-sample ratio / clockwise radians, each kind begins on its first change) | `WebGestureSystem` (`nativeview-gestures-web`) runs the shared `GestureEngineState` over a replica `NodeStore` of the gesture rows (real `NodeId`s via `create_at`, parent links from the DOM `data-nv-id` chain), writes `touch-action` through `write_inline_css` (an explicit `Interaction::touch_action` wins), attaches listeners only while rows exist or a gesture is running, and keeps one `setTimeout` / `requestAnimationFrame` on `TickDemand`. The browser owns scrolling and the app's DOM pointer stream, so `take_over` sends the app no `pointercancel` on the Web. |
| **Apple AppKit & UIKit** (`packages/backends/apple`) | Wired (`UITouch` / `NSEvent`) | **Shipped (AppKit):** the host's local event monitor takes `NSEventTypeMagnify` (`1 + magnification`) and `NSEventTypeRotate` (`-rotation * π / 180`) with `event.phase`, at the cursor, for a gesture that began over the surface (followed to its end) → `push_trackpad_raw` | UIKit gets multi-touch natively via `touchesBegan/Moved/Ended/Cancelled`; iPad trackpad pinch (only exposed through `UIPinchGestureRecognizer`) is not forwarded yet. |
| **SwiftUI** (`packages/backends/swiftui`) | Wired (`UITouch` / `NSEvent`) | **Shipped:** the macOS pointer-forwarding `NSView` overrides `magnify(with:)` & `rotate(with:)` (same mapping as AppKit) → `NvSurfaceController.dispatchTrackpadRaw` (`pushTrackpadRaw`) | Same `SurfaceRuntime` pipeline as AppKit/UIKit. |
| **Android Views** (`packages/backends/android`) | Wired (`MotionEvent` multi-pointer + stylus); 5-contact down / move / pointer-up / cancel forwarding covered by `MultiTouchForwardingTest` | Open: Android 14+ touchpad pinch (`MotionEvent.CLASSIFICATION_PINCH`, `AXIS_GESTURE_PINCH_SCALE_FACTOR`) → `Magnify` | Verify 2-finger pinch/rotate & swipe-in-scroll live on Android Emulator. |
| **Jetpack Compose** (`packages/backends/compose`) | Wired (`PointerInputChange` multi-pointer); a cancelled stream (Compose's synthetic consumed release) is `PointerCancel`, never `PointerUp`; covered by `NvSurfaceMultiTouchTest` | Same as Android Views | Verify live on Android Emulator. |
| **Flutter** (`packages/backends/flutter`) | Wired (`RenderNvCanvas` multi-pointer) | **Shipped:** `PointerPanZoomStartEvent` / `PointerPanZoomUpdateEvent` / `PointerPanZoomEndEvent` → `RuntimeEvent.magnifyRaw` / `rotateRaw` (`NvPanZoomPinch`): Flutter's cumulative `scale` (macOS: `2^Σmagnification`) and clockwise `rotation` (radians) become per-sample ratios / differences; each kind begins on its first change, so a plain two-finger scroll emits neither | The same stream still drives two-finger scrolling through `apply_scroll_chain`. |
| **GTK4** (`packages/backends/gtk`) | Wired (`GdkEvent` touch sequences) | **Shipped:** the capture-phase legacy controller in `TopLayer.cpp` takes `GDK_TOUCHPAD_PINCH` (cumulative `pinch_scale`, clockwise radian `pinch_angle_delta`, `BEGIN` / `UPDATE` / `END` / `CANCEL`) → `host::TrackpadPinch` → `dispatch_magnify_raw` / `dispatch_rotate_raw` (`GtkGestureZoom` / `GtkGestureRotate` also fire for two-finger touchscreens, which already reach the recognizers as touch contacts) | Wayland (`zwp_pointer_gestures_v1`) and X11 (XI 2.4) touchpads. |
| **Qt 6** (`packages/backends/qt`) | Wired (`QTouchEvent`) | **Shipped:** `QNativeGestureEvent` (`ZoomNativeGesture`: additive delta → `1 + value`; `RotateNativeGesture`: clockwise degrees; `Begin/EndNativeGesture`) in `WidgetTopLayer.cpp` (application filter, propagation de-duplicated) & `QuickInput.cpp` (`NvQtQuickItem::event`) → `QtHost::dispatch_native_gesture` → `host::TrackpadPinch` | Qt emits native gestures on macOS and Wayland. |
| **Windows** (`packages/backends/windows`) | Wired (`WM_POINTER*` touch + pen) | **Shipped:** Ctrl+`WM_MOUSEWHEEL` (how a Precision Touchpad pinch reaches a window without DirectManipulation) → `Magnify` (`e^(0.1 · notches)`, a 150 ms idle timer ends the burst) via `NvWinHost::wheel_pinch`; Ctrl+wheel no longer scrolls. `WM_GESTURE` is not used: the window consumes `WM_POINTER`, so touchscreen pinch / rotate reach the recognizers as touch contacts | Touchpad rotation has no Win32 message without DirectManipulation. |
| **Headless** (`packages/backends/headless`) | Synthetic pointer helpers | Add `dispatch_touch`, `dispatch_magnify`, `dispatch_rotate`, `advance_time_ms` test helpers | Enables `< 50 ms` deterministic multi-touch, timing, and composition test suites. |

---

## 8. Performance, Memory & Verification Plan

### Zero-Allocation & Latency Guarantees

- **CountingAlloc guards**: Steady-state pointer move, multi-touch pinch/rotate update, arena arbitration, deadline tick, and `NV_TABLE_GESTURE` event emission MUST run with `CountingAlloc == 0`.
- **Benchmarks (`packages/modules/gestures/benches/bench.rs`)**:
  - `gesture_pan_move_120hz` (target `< 500 ns` / sample, `0` allocs)
  - `gesture_simultaneous_pinch_rotate_pan` (2-finger + 3-finger re-anchor, `0` allocs)
  - `gesture_exclusive_double_tap_arbitration` (`0` allocs)
  - `gesture_graph_compile_and_sync`

### Edge Cases Tested in Depth

1. Single tap vs double tap: tap 1 waits `double_tap_ms`, fires on deadline; tap 2 within window + slop fires `DoubleTap` and fails `Tap`; tap 2 outside slop fails `DoubleTap` and starts a fresh sequence.
2. Horizontal `Pan`/`Swipe` (`active_offset_x`, `fail_offset_y`) inside vertical `ScrollView`: vertical drag hands off cleanly to `ScrollDrag` without firing `Pan::on_start`; horizontal drag cancels `ScrollDrag` and fires `Pan` + release velocity; `on_finalize` ALWAYS fires.
3. 3rd-finger add/remove mid-`Pinch` + `Rotate`: zero scale/angle/focal jump; lifting below 2 fingers ends `Pinch`/`Rotate` cleanly while 1-finger `Pan` continues smoothly.
4. `Sequenced(LongPress, Pan)`: moving before `min_duration_ms` fails `LongPress` and never enters `Pan`; holding past `min_duration_ms` activates `LongPress` and seamlessly enters `Pan` without lifting finger.
5. Cross-node `GestureHandle` (`simultaneous_with`, `require_to_fail`, `blocks`) + dynamic node unmount mid-gesture → clean `Cancelled` + `on_finalize(false)` (no dangling `NodeId` or leaked slots).
6. Window blur / `NV_POINTER_ID_ALL` cancel mid-gesture → all active recognizers transition to `Cancelled` + `on_finalize(false)` and reset to `Undetermined`, `TickDemand` returns to `Idle`.
7. Mouse + Pen + Touch: `mouse_drag_slop_px` (4 px) vs `touch_slop_dp` (8 dp), right-click button filtering, desktop trackpad `Magnify` + `Rotate` sign conventions and phase termination.
8. Web Chrome CDP live verification: CSS `touch-action` attributes set accurately, zero idle listeners when unmounted, `ctrlKey` wheel pinch calls `preventDefault()`, visual screenshot inspection of showcase.

---

## 9. Phased Delivery Slices

- **Slice 0 — Core ABI & Arena Foundation (`core/abi`, `core/host-*`, `core/engine`, `core/layout`, `core/runtime`)**:
  - Add `InteractionEvent::Magnify` & `Rotate`, `NvTrackpadPhase`, `NV_TABLE_GESTURE`, `GestureEventKind`, codegen parity (`cargo xtask codegen abi`), and `host-{cxx,swift,java,dart,ts}` raw push helpers.
  - Add `GestureState`, `PointerSample`, `TrackpadSample`, `MultiDeadline` to `packages/core/engine/src/ext/gesture/` and the `GestureEngine` seam to `packages/core/layout` (§5.3).
  - Wire `LaidOutScene::set_gesture_engine`, raw `Magnify`/`Rotate` hit-testing, and `RuntimeBuilder::gesture_engine` / `SurfaceRuntime::set_gesture_engine` / `SkiaBackend::set_gesture_engine` / `Headless` test helpers.
- **Slice 1 — `packages/modules/gestures` Core Engine & Recognizers**:
  - Scaffold crate (`nv new module gestures`), implement sparse `nv.gesture` table + `GestureGraphRes`, 6-state FSM manager, all built-ins (`Tap`/`MultiTap`, `LongPress`, `Pan` with `active_offset`/`fail_offset`/`activate_after_long_press`, `Swipe`, `Pinch`, `Rotate`, `Manual`/`GestureStateManager`), composition algebra (`Simultaneous`/`Exclusive`/`Race`/`Sequenced`), cross-node `GestureHandle` relations, the `GestureEngine` implementation, and the module-local custom `GestureRecognizer` seam (§5.2; `EdgeSwipeRecognizer` + `TwoFingerTapRecognizer`).
  - Full unit test suite + `CountingAlloc == 0` tests + Criterion benchmarks.
- **Slice 2 — `view!` Ergonomics, Runtime Integration & Haptics Synergy**:
  - `NodeGestureExt` (`.gesture`, `.simultaneous_gesture`, `.high_priority_gesture`, `.on_double_tap`, `.on_long_press`, `.on_pan`, `.on_swipe`, `.on_pinch`, `.on_rotate`), automatic `TouchAction` derivation, Stage 2 (`LaidOutScene`) + Stage 3 (`ReactiveSurface` fallback + dedup), `skia-shell` registration, and `nativeview` umbrella re-export.
- **Slice 3 — Web Parity (`packages/modules/gestures/web`)**:
  - `WebGestureSystem` (`WebTableSystem`), CSS `touch-action` sync, DOM `PointerEvent` + `wheel`/`ctrlKey` + Safari `gesture*` bridge into the shared Rust `GestureEngine`, coalesced `TickDemand` timer, zero idle listeners, and headless Chrome CDP E2E tests.
- **Slice 4 — All-Platform Trackpad Magnify/Rotate & Host Parity**:
  - Wire OS trackpad `Magnify` & `Rotate` across `skia-desktop` (`winit`), `apple` (AppKit), `swiftui`, `flutter`, `gtk`, `qt`, and `windows`, plus multi-touch conformance tests on `android` & `compose`.
- **Slice 5 — Standalone Interactive Showcase & Live Multi-OS QA**:
  - `packages/modules/gestures/example/` showcasing: (1) Photo/Canvas `Simultaneous(Pinch, Rotate, Pan)` + `Exclusive(DoubleTap, Tap)` reset, (2) Swipe-to-dismiss cards inside a vertical `ScrollView` (`active_offset_x` / `fail_offset_y`), (3) `Sequenced(LongPress, Pan)` drag-to-reorder list with spring settle & haptic tick, (4) `Manual` / custom `EdgeSwipe` & live FSM state inspector.
  - Live visual/interactive verification across Web Chrome CDP (with screenshot inspection), Skia desktop, macOS/iOS Simulator, Android Emulator, and Flutter, followed by fresh-eyes adversarial review.
  - **Delivered**: the Gesture Lab is one Rust `view!` app on every host (no recognizer code in Swift, Kotlin or Dart): Skia desktop installs `RuntimeGestureEngine` (`DesktopHostBridge::configure_backend`), the Web registers `WebGestureSystem`, and macOS AppKit / iOS / Android / Flutter load it through `nv_get_interface` into `libnv_runtime`, where the surface recognizes (Stage 3). Dogfooding fixed: Stage 3 custom recognizers read the viewport from the surface's root trait store (they had a fixed `[0, 0]`); the web mount element must be a flex column for full-height apps; activating gesture events carry values a short gesture never updates; Android builds of the example skip the Skia desktop dependencies; on `libnv_runtime` hosts, Stage 3 deadlines run on the runtime's frame clock (`ReactiveSurface::tick` / `tick_demand` → `NvApp::tick` / `tick_demand` → `NvFrameApi`, `NV_IFACE_FRAME = 9`; `SurfaceRuntime::tick_ex` ticks the app only on the frame its demand names) and the runtime sends the root `Layout` (viewport) event on attach and on every viewport change. Open findings are in [docs/BACKLOG.md](../BACKLOG.md).
