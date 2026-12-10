# Cross-Platform Animation, Layout Projection & Shared Element System

**Status:** Pillars 1–4 shipped on the native runtime hooks, Skia, and the Web. Native C-ABI hosts run the app's motion hooks (`NV_IFACE_TICK_HOOKS`) on their own frame loop: the Kitchen Sink animation card (spinner, pulse, `Presence` hide / show, tab pill, `Timeline` bars, spring puck) plays live on the iOS Simulator (UIKit) and, host-paced, in the macOS `motion_card` test; open items are in `docs/BACKLOG.md`.
**Related Docs:** [docs/architecture.md](../architecture.md), [docs/design/composable-gestures.md](./composable-gestures.md), [docs/design/styling-system.md](./styling-system.md)
**Inspirations & Contrast:** [software-mansion/react-native-reanimated](https://github.com/software-mansion/react-native-reanimated) (v4 CSS + SharedValues + Layout Animations), [motiondivision/motion](https://github.com/motiondivision/motion) (Projection Tree FLIP + Scale Correction + `AnimatePresence` + `MotionValue` + WAAPI hybrid)

---

## 1. Goals, Non-Goals & Core Thesis

### Core Thesis

React Native Reanimated needs a secondary JS VM (`react-native-worklets`) only because RN runs app code on an async JS thread off the UI thread. `native-view-engine` runs native Rust directly on the host's frame tick via zero-allocation `ScenePublishOverrides` (and compiles to native CSS/WAAPI on Web). We therefore combine:

1. **Reanimated 4's Dual-Tier Model**: Zero-boilerplate declarative CSS-like transitions & `@keyframes` for 80% of UI state changes, paired with imperative reactive `MotionValue`s + composable physics modifiers (`with_spring`, `with_decay`, `with_sequence`, `with_repeat`, `interpolate`) for continuous, gesture-driven, and choreographed motion.
2. **Motion's Layout Projection & Presence Engine**: `Presence` (`Sync` / `Wait` / `PopLayout`) and a FLIP projection engine (`layout`, `layout_position`, `layout_id`) with child inverse-scale and border-radius distortion correction, unified with Shared Element Transitions.
3. **Pure CSS/WAAPI on Web (Zero WASM `rAF` Tick Loop)**: All Web animations run off-main-thread on the browser compositor via CSS `transition`, `@keyframes`, `@starting-style`, `scroll()`/`view()`, and WAAPI (`Element.animate`). Because `nativeview-physics` solves `SpringState` and `DecayState` in **closed analytical form**, Web compiles spring/decay trajectories directly into WAAPI keyframes/easings and recovers exact mid-flight `(position, velocity)` on interruption from `animation.currentTime` without running any WASM frame loop.

### Goals

1. **Pillar 1 — Unified Declarative Engine & `@keyframes`**: Single zero-alloc channel engine shared by `DeclarativeMotionTickHook` (all native hosts) and `MotionDriver` (Skia — restoring true mid-flight spring velocity preservation); full CSS `@keyframes` (`nv.res.animations`) + Tailwind `animate-{spin,pulse,bounce,ping}`; automatic `@starting-style` mount entry; ergonomic `view!` modifiers.
2. **Pillar 2 — `Presence`, FLIP Layout & 100%-Correct Shared Element Transitions**: `Presence` lifecycle controller (`Sync`/`Wait`/`PopLayout`), entering/exiting presets (`FadeIn`/`SlideInDown`/`ZoomIn`/custom `Keyframe`), universal FLIP layout animation with child scale-correction, and rock-solid Shared Element Transitions (`layout_id`, `LayoutGroup`, top-layer clip-escape, aspect-ratio/border-radius correction, cross-fade & live-node handoff, 4-axis velocity-preserving interruption, interactive gesture scrubbing).
3. **Pillar 3 — Zero-Rerender `MotionValue` Graph & Modifiers**: `MotionValue<f32>` (plus color/transform), `use_spring`, `use_derived`, `use_velocity`, `interpolate`/`interpolate_color`, and Reanimated-style modifiers (`with_spring`, `with_timing`, `with_decay`, `with_delay`, `with_sequence`, `with_repeat`, `with_clamp`, `cancel_animation`) writing directly to `ScenePublishOverrides` (native/Skia) or WAAPI/inline style (Web) with zero reactive view re-renders.
4. **Pillar 4 — Gesture-Driven Physics & Choreography**: Direct bindings from `packages/modules/gestures` (`PanEvent`, `PinchEvent`, `RotateEvent`, `SwipeEvent`, `EdgeSwipeRecognizer`) + `RubberBandSpec`/`DecaySpec`/`SpringSpec` into `MotionValue`s (draggable cards, elastic constraints, snap-point bottom sheets, swipe-to-dismiss, interactive shared-element edge-swipe back), plus `stagger`, parent→child variants, and imperative `Timeline` sequences.
5. **Strict Engine Invariants**:
   - Zero core table growth (`[INV:core-tables-minimal-box-set]` stays at 14 tables; all new state lives in `packages/modules/motion`).
   - Zero backend dependencies on modules (`[INV:module-and-host-boundaries]`).
   - `CountingAlloc == 0` in steady-state 120 Hz active and idle ticks (`TickDemand::Idle` at 0% CPU when settled).
   - Full platform parity across Web (Pure CSS/WAAPI), Skia, Apple (AppKit/UIKit/SwiftUI), Android (Views/Compose), Flutter, GTK4, Qt6, and Windows.
   - First-class `prefers-reduced-motion` across every primitive (transitions, keyframes, presence, FLIP, shared elements, and `MotionValue`s).

### Non-Goals

- Running a WASM `requestAnimationFrame` tick loop on Web.
- Adding a JS worklet VM or duplicating `packages/modules/gestures` recognition logic.
- Designer vector playback (`Lottie` / `Rive`) — tracked separately as an opt-in module.

---

## 2. Layer Placement & Architecture Overview

```
Authoring Surface (packages/modules/motion + view! modifiers + thin Motion/Presence wrappers)
  ├─ Declarative: TypedStyle/tw! (transition-*, animate-*, starting:*) + .entering()/.exiting()/.layout()/.layout_id()
  ├─ Imperative/Reactive: MotionValue<f32>, use_motion_value, use_spring, use_derived, with_spring/timing/decay/sequence/repeat
  └─ Gestures & Choreography: .drag(...) / .bind_pan(...) / Timeline / stagger / LayoutGroup
         │
         ▼
NodeStore Sparse Table `nv.motion` (packages/modules/motion)
  ├─ transitions:       Res<Transitions>        (existing, 7 words/spec)
  ├─ scroll_animations: Res<ScrollAnimations>   (existing)
  ├─ animations:        Res<Animations>         (declarative @keyframes + play_state/iteration/direction/fill)
  ├─ starting_pose:     Res<StartingPose>       (@starting-style mount entry pose)
  └─ layout_flags:      MotionLayoutSpec        (NEW: 1-2 words: layout/position/preserve_aspect/layout_id Key64/enter-exit pose)
         │
         ├───────────────────────────────────────────────────────────┐
         ▼                                                           ▼
Native & Skia Runtime Path (Zero-Alloc 120 Hz)            Web Path (Pure CSS / WAAPI, 0 WASM rAF)
  Single shared `MotionEngine` core in `nativeview-motion`  `MotionWebSystem` (`packages/modules/motion/web`)
  ├─ DeclarativeMotionTickHook (all 9 native hosts: the    ├─ CSS `transition` + `linear()` springs
  │   app registers it via `NV_IFACE_TICK_HOOKS`)           ├─ CSS `@keyframes` + `animation:*` + `@starting-style`
  ├─ MotionDriver (Skia `SkiaFrameHook`, delegates to       ├─ CSS `scroll()` / `view()` timelines
  │   same `MotionEngine` — zero duplicated physics!)       ├─ WAAPI `Element.animate(...)` for FLIP, Shared Elements,
  ├─ MotionValueArena (direct `ScenePublishOverrides`,      │   Presence exits, and `MotionValue` springs/decays
  │   0 reactive re-renders)                                ├─ Analytical mid-flight interruption via `anim.currentTime`
  └─ ProjectionEngine (pre/post `LaidOutScene` rects,       ├─ Top-layer `popover="manual"` / fixed flight container
      4-axis springs, child scale-correction,               │   (or optional `document.startViewTransition`)
      `OVERRIDE_TOP_LAYER_PROMOTE` clip-escape)             └─ Event-driven `animation.finished` / `transitionend`
```

### Crate & Seam Ownership

| Crate | Change | Invariants Preserved |
| :--- | :--- | :--- |
| `packages/core/physics` | Add analytical `SpringState::eval_at(spec, t_s) -> (value, velocity)` and `DecayState::eval_at(spec, t_s) -> (value, velocity)` + `sample_waapi_stops(...)` helper (pure `f64`, 0-alloc stack/sink output) + 4-axis `FlipFlight4D` (replacing 1D-only `HeroFlight` limits while keeping `HeroRect`/`FlipTransform`). | Zero deps, `wasm32`-clean, 0-alloc. |
| `packages/core/abi` + `packages/core/engine` | Add `OVERRIDE_TOP_LAYER_PROMOTE` (1 bit in `NodePublishOverride::mask`) + optional `OVERRIDE_CLIP_RECT` (4 `f32` inset clip for `ClipMorph` aspect-safe image/video shared transitions). | `NvEvent == 64 B`, zero new `NvRuntimeApi` entries, additive mask bits. |
| `packages/core/runtime` + `packages/core/compositor` | Honor `OVERRIDE_TOP_LAYER_PROMOTE` by shadowing `top_layer_states[idx] = NV_TOP_LAYER_STATE_HOISTED` in published `NvSceneView` / `CompositorScene` without touching layout. | Zero host-language changes across Apple/Android/Flutter/GTK/Qt/Windows — all hosts already read `top_layer_states`. |
| `packages/core/style-syntax` + `packages/core/style` | Add `animate-{none,spin,pulse,bounce,ping}`, `animate-[...]`, and `MotionStyleSpec` fields for named keyframe presets & exit poses. | Zero dependency from `style` to `motion` (uses existing `StyleExtension` hook). |
| `packages/core/view` | Add lightweight lifecycle hook for `Presence` (deferred scope/region disposal until async/event completion callback fires) and `Modifier` ergonomics. | Zero dependency from `view` to `motion`. |
| `packages/modules/motion` | Unified `MotionEngine` core, `Keyframes`/`AnimationSpec`, `ProjectionEngine` (FLIP + Shared Element Transitions + scale correction), `MotionValue` arena + modifiers (`with_*`, `interpolate`), `view` module (`Presence`, `Motion`, `LayoutGroup`, `NodeMotionExt`), `Timeline`/`stagger`, gesture bridges. | Standalone module; `CountingAlloc == 0` in steady state. |
| `packages/modules/motion/skia` | Thin adapter delegating directly to `nativeview_motion::MotionEngine` (removes duplicated `TimedTransition`-only visual/transform state machine). | Fixes Skia velocity-preserving spring retargeting & cuts code duplication. |
| `packages/modules/motion/web` | Pure CSS/WAAPI engine: `@keyframes`, `@starting-style`, WAAPI FLIP + child inverse-scale + border-radius correction, WAAPI `MotionValue` compiler + `currentTime` analytical interruption, `Presence` `Animation.finished` completion wiring, Shared Element flight layer. | Zero WASM `rAF` tick loop; zero idle DOM listeners. |
| `packages/framework/router` | Rebase `Hero` / `HeroRegistry` onto `nativeview-motion`'s universal `layout_id` / `ProjectionEngine` (eliminating duplicate signal-driven hero loop while preserving route-stack ownership & swipe-back scrubbing). | Single source of truth for shared elements everywhere. |

---

## 3. Pillar 1 — Unified Declarative Engine & `@keyframes`

### 3.1 Unifying `MotionDriver` (Skia) and `DeclarativeMotionTickHook` (Native Hosts)

Before Slice 1A, `MotionDriver` reimplemented visual/transform transitions with `TimedTransition` only (dropping live spring velocity on interruption) and duplicated the anchored-rect axis state machine (`RectAxisAnim`), while `DeclarativeMotionTickHook` ran real `SpringState` channels.

**Shipped in Slice 1A** — `nativeview_motion::engine` (`packages/modules/motion/src/engine/`):

- `ChannelAnim<V: ChannelValue>` (`ScalarAnim`, `ColorAnim`, `TransformAnim`): one generic spring/eased state machine (start-or-retarget with velocity preservation, delay consumption, one-frame start deferral, reduced-motion snap, scroll `shift_by`).
- `NodeChannels`: a node's background, border color, corner radius, opacity, text color, and transform channels, retargeted by `ChannelMask` (state changes, `MotionPose` enter/exit) and stepped together with paint/composite/settle-group reporting.
- `RectChannels`: 4-axis anchored layout rect (`retarget`, `shift`, `cancel_unspecified`).
- `DeclarativeMotionTickHook` (sync, enter/exit commands, layout) and Skia `MotionDriver` (visual, transform, `layout_rect.rs`) both drive these; Skia clears the start deferral immediately because it paints the start value in the commit frame.
- Node tracking stays per adapter: the hook keeps dense slots and publishes `ScenePublishOverrides` (exit holds, scroll-driven values, C-ABI sources), while Skia receives state-rule-resolved `NodeTargets` and applies values at paint time. Slice 1B adds `engine::KeyframePlayer` next to `NodeChannels`, so both adapters gained `@keyframes` at once.

**Native hosts** (macOS / iOS AppKit and UIKit, SwiftUI, Android Views and Compose, Flutter, Windows, GTK4, Qt 6): the app supplies the hooks. `NvApp::install_tick_hooks` calls `nativeview_motion::install_tick_hooks(hooks, values)`, which registers `DeclarativeMotionTickHook` and `MotionValueTickHook` (over that surface's `MotionValues` arena) through the runtime's `NvTickHookRegistrar`. `export_nv_app!` carries the call over the optional `NV_IFACE_TICK_HOOKS` interface, so both hooks run from the app's own image: they see its presence-exit registry and its arena. Every native backend paints the published `nv.transform` with the reference matrix of `Transform2D::to_surface_matrix_2d` (AppKit / UIKit layer transforms, SwiftUI `GraphicsContext`, Android View properties and Compose `graphicsLayer`, GTK allocation transforms, Qt scene-graph matrices / a Widgets effect, the Direct2D world transform), so transform channels animate on every host. Each hook reaches the runtime as an `NvTickHookVtable` built from `AppTickHook` (it reads commits, layout, and scroll through borrowed C views, since the runtime may live in another image) and receives its slot's wake callback through `bind_waker`, so `MotionValue::set` / `animate` or a queued shared-element command wakes an idle host without a commit. The runtime records every hook an app registered and removes and destroys them before that app is dropped, detached, or replaced by a hot reload (while its image is still loaded), then installs the new app's. Hosts carry no motion code.

### 3.2 Declarative `@keyframes` (`nv.res.animations`)

Extend sparse `nv.motion` with `animations: Res<Animations>` (`FlatResource`, validated word slice):

```rust
pub struct AnimationSpec {
    pub id: Key64,                    // content/name hash (used to detect restart vs unchanged)
    pub duration_ms: DurationMs,
    pub delay_ms: DurationMs,
    pub default_easing: EasingCurve,
    pub iteration_count: IterationCount, // Finite(f32) | Infinite
    pub direction: AnimationDirection,   // Normal | Reverse | Alternate | AlternateReverse
    pub fill_mode: AnimationFillMode,    // None | Forwards | Backwards | Both
    pub play_state: AnimationPlayState,  // Running | Paused
    pub reduced_motion: ReducedMotionBehavior, // InstantEnd | Pause | FadeOnly | Keep
    pub keyframes: Arc<[KeyframeStep]>,  // sorted offsets 0.0..=1.0, per-step optional easing + channel values
}
```

Animatable keyframe channels: `opacity`, `background`, `border_color`, `text_color`, `border_radius`, `translate_x`, `translate_y`, `scale_x`, `scale_y`, `rotate_deg`.

- **Built-in presets & `tw!` classes**: `animate-spin`, `animate-pulse`, `animate-bounce`, `animate-ping`, `animate-none`.
- **Web compilation**: Content-addressed `@keyframes nv-kf-<8hex> { ... }` + `.nv-a-<8hex> { animation: ... }` in `MotionWebSystem`, deduplicated by resource words, with `@media (prefers-reduced-motion:reduce)` handling. Zero JS!
- **Native/Skia execution**: Evaluated inside `MotionEngine::tick` with zero heap allocations; `Paused` and settled `Forwards` animations report `TickDemand::Idle` while retaining their held override.

**Shipped in Slice 1B** — `nativeview_motion::keyframes` + `engine::KeyframePlayer`:

- Evaluation follows CSS per-property semantics: each channel group (opacity, background, border color, text color, border radius, transform) interpolates between the steps that set it; missing `0%`/`100%` steps take the underlying value; the transform is one group whose unset axes keep the authored transform. Web emits every transform keyframe as a full `translate() scale() rotate()` list with explicit authored endpoints, so both sides interpolate the same numbers.
- `TranslateUnit::Percent` resolves translations against the node's laid-out box (hook: cached layout rects; Skia: `after_layout`), so `animate-bounce` moves by 25 % of the node height like Tailwind.
- `ReducedMotionBehavior::InstantEnd` shows the final pose only for finite, forwards-filling animations and removes the rest; `Pause` freezes the clock; `FadeOnly` keeps only opacity; `Keep` plays unchanged. Web mirrors each in `@media (prefers-reduced-motion:reduce)`.
- Several animations stack in list order: each sees the previous result as its underlying value.

### 3.3 Automatic `@starting-style` Mount Entry

- When a node carrying `starting:*` (`MotionStyleSpec::has_starting_pose()`) is newly created:
  - **Web**: `MotionWebSystem` emits a native CSS `@starting-style { .nv-ss-<hash> { opacity: ...; transform: ...; } }` rule — zero JS!
  - **Native/Skia**: `MotionEngine::on_commit` detects newly created nodes with a starting pose on `nv.motion` and seeds their initial channel state on frame 0 (before first publish — zero flash!), transitioning immediately to the authored target using the node's `TransitionSpec`.

**Shipped in Slice 1C**: the pose lives in `nv.motion`'s `starting_pose` (`StartingPose`, any `MotionPose` channel). `MotionStyleSpec::starting_*` lowers into it through `apply_motion_style`, which writes only the `nv.motion` fields whose lowered value changed (transitions, animations, starting pose), so styles never clobber fields set by `NodeMotionExt` or other code. Only nodes in the commit's `created` list enter; adding a starting pose to an existing node does not replay the entry. The Web rule is `@starting-style{.nv-ss-<hash>.nv-ss-<hash>{...}}` (doubled class so it wins over the node's own rule in the same layer).

---

## 4. Pillar 2 — `Presence`, Universal FLIP Layout & 100%-Correct Shared Element Transitions

### 4.1 `Presence` (`AnimatePresence`) Lifecycle

`view!` control flow (`Show`, `Match`, `ForKeyed`) currently disposes child scopes synchronously (`cx.dispose_scope(old)`). To support exit animations cleanly without bloating core `Show`/`For`:

- Add a thin `Presence` primitive (`Presence::show`, `Presence::match_key`, `Presence::for_keyed`) with 3 modes:
  1. **`PresenceMode::Sync`** (default): Exiting and entering children animate simultaneously.
  2. **`PresenceMode::Wait`**: Holds mounting the incoming child until every exiting child completes its exit animation.
  3. **`PresenceMode::PopLayout`**: Immediately marks exiting children out-of-flow (anchoring them at their exact pre-exit viewport rect via `OVERRIDE_RECT` / Web `position: absolute` at their snapshot rect) so siblings reflow immediately with FLIP while the exiting node animates out!
- **Exit Completion Signaling**:
  - **Native/Skia**: `MotionEngine` tracks exit animations per `NodeId` and invokes a single zero-alloc completion callback when all exit channels settle (or immediately on `prefers-reduced-motion` / cancellation / re-enter!).
  - **Web (Zero `rAF`)**: `MotionWebSystem` runs the exit WAAPI animation (`element.animate(...)`) or listens to `transitionend`/`animationend`, resolving the presence cleanup callback on `animation.finished` (with a safety timeout equal to `duration + delay + 50ms` so hidden/detached tabs never leak exiting nodes!).
- **Re-entry Interruption**: If `when` flips `true → false → true` mid-exit, `Presence` cancels the pending removal and smoothly reverses the in-flight spring/WAAPI animation back to the entered state with preserved velocity (never destroys and recreates state!).
- **Typed Entering / Exiting Presets**: `FadeIn`/`FadeOut`, `SlideInUp`/`Down`/`Left`/`Right`, `ZoomIn`/`ZoomOut`, `ScaleIn`/`ScaleOut`, plus builder chaining (`.duration(250)`, `.spring(SpringSpec::snappy())`, `.delay(50)`) and custom `Keyframe` sequences.

**Shipped in Slice 2A** — `nativeview_motion::presence` (`packages/modules/motion/src/presence/`):

- **Store IR, not handle commands**: exit intent travels through `nv.motion`'s `presence` field (`PresenceMotion`, `nv.res.presence`: enter spec, exit pose + spec, and the `ExitToken` of a running exit), so the native hook (in-process and C-ABI commit views), Skia `MotionDriver`, and `MotionWebSystem` all read the same data. `DeclarativeMotionHandle::{trigger_enter, trigger_exit, cancel_exit}` stay for imperative use; the hook reuses their exit-hold / retarget internals for presence exits.
- **Completion**: backends call `settle_exit(token)` once an exit stops moving (pose exits: transition channels; keyframe exits: keyframe players / CSS animations), immediately when nothing animates (reduced motion, pose equal to the presented values). `Presence` registers a listener per token (`on_exit_settled`) that bumps a `SharedSignal`, waking the owning surface from any thread or promise callback; cancelled exits call `forget_exit`, so late reports are ignored. Exits settle on their own channels: a pose exit reports once the exit pose's channels stop (other channels still animating, such as an entry slide, neither delay it nor return the exited values), a keyframe exit once its keyframes stop. The registry is a static of the image that links `nativeview-motion`. On native hosts the declarative hook runs from the app's own image (see *Native hosts* below), so it reports into the registry `Presence` listens on.
- **`Presence::{show(+fallback), match_key, for_keyed}`**: each child mounts into its own detached `ChildGroupTree` group (zero wrapper nodes) under a scope that provides the child's `EntryCx`; `.entering` / `.exiting` register with the nearest one. Exiting roots get `pointer-events: none` + `aria-hidden` (all modes) and, in `PopLayout`, `position: absolute` at their last laid-out rect relative to the parent (from `register_node_rect` observers, refreshed on every reconcile; a root with no rect yet is pinned once its first layout reports one); re-entry restores the snapshot, clears the token, and backends retarget from the presented values with the enter (else exit) spec, keeping spring velocity. Exiting children keep their place after the nearest preceding present key, also when that child exits in turn or is removed.
- **Core seam (`packages/core/view`, no motion dependency)**: public `with_mount_cx`, `ChildTarget::region`, `MountCx::{regions_mut, collect_region_nodes, register_node_rect, unregister_node_rect}`, and `ChildGroupTree::collect_nodes`.
- **Web**: `MotionWebSystem::commit_node` plans each presence animation (`plan_presence`, pure and host-tested) and runs it with `element.animate(...)` (id `nv-presence`): two keyframes + CSS easing for timed specs, `sample_spring_waapi_stops` stops + `easing: "linear"` for springs. Exits fill forwards and settle on `animation.finished` plus a `duration + delay + 50 ms` timer that is cleared when the animation settles, the exit is replaced, or the node is removed; an exit with nothing to wait for (no element, a detached element, no running animation) settles in the commit. Returns (and exits interrupting an entry) read the running animation's `currentTime` and start from the exact progress; a spring keeps the value velocity, scaled by the old over the new segment span. A presence `enter` spec replaces the `@starting-style` rule for that node. No per-frame script.

### 4.2 Universal FLIP Layout Engine (`layout`, `layout_position`, `layout_id`)

Unlike existing `anchor-fill` rect glide (which mutates `OVERRIDE_RECT` and only works for anchored nodes), general layout animation animates **any** flexbox/grid item when its box moves or resizes (list insert/remove/reorder, accordion expand, sidebar toggle, responsive wrap) via GPU compositor transforms:

- **Opt-in Modes (`LayoutAnimMode`)**:
  - `LayoutAnimMode::Bounds` (`layout`): Animates position AND size via `translate + scale`, with automatic **child scale-distortion correction** and **border-radius correction**.
  - `LayoutAnimMode::Position` (`layout_position`): Animates position only (`translate`), snapping size immediately (ideal for containers with reflowing text or variable-aspect children).
  - `LayoutAnimMode::PreserveAspect` (`layout_preserve_aspect`): Automatically receives inverse scale `(1/sx, 1/sy)` relative to any animating `Bounds` ancestor so text, icons, and avatars stay crisp and undistorted!
- **Border-Radius Distortion Compensation**:
  - When a box of target size `(tw, th)` and radius `r` is rendered with FLIP scale `(sx, sy)`, naive scaling turns circular corners into ellipses `(r*sx, r*sy)`.
  - We compute compensated radius (`r_eff = r / sx.min(sy)` for uniform radius, and elliptical `(r / sx, r / sy)` on Web via WAAPI `borderRadius: "${rx}px / ${ry}px"` and Skia/native once per-axis radii land), plus interpolate between source `r_from` and target `r_to`!

### 4.3 Shared Element Transitions (`layout_id`) — All 12 Edge Cases Solved

Shared Element Transitions are notoriously fragile because naive implementations break as soon as real app layouts appear. Every one of the 12 classic failure modes is addressed by design:

| # | Failure Mode | Exact Architectural Solution |
| :-: | :--- | :--- |
| **1** | **Ancestor clipping & z-order** (source inside `overflow: scroll/hidden` list, destination in modal/detail; flying card clips or slides behind header/tab bar) | **Native/Skia**: Publish-time `OVERRIDE_TOP_LAYER_PROMOTE` shadows `top_layer_states[id] = NV_TOP_LAYER_STATE_HOISTED` during active flight — zero reparenting, zero layout change, works automatically on all 9 native hosts + Skia. **Web**: Promotes flying element into top layer (`popover="manual"` + `showPopover()` or fixed viewport flight portal) during active WAAPI flight, restoring seamlessly on `animation.finished`. |
| **2** | **Aspect-ratio mismatch & child text/image stretching** (`80×80` thumbnail → `360×200` banner) | Three explicit `SharedContentMode`s: (a) `ScaleCorrect` (default: GPU FLIP + automatic inverse-scale on `PreserveAspect`/text descendants + border-radius compensation), (b) `ClipMorph` (lays out media/image at target aspect, animates `OVERRIDE_CLIP_RECT` / CSS `clip-path: inset(...) round ...` so photos/videos NEVER stretch), (c) `LiveTransfer` (reparents/moves one live node such as `<VideoPlayer>` or `<CameraPreview>` with zero frame drops). |
| **3** | **Coordinate-space mismatch** (different scroll containers, nested ancestor transforms, sticky/fixed/modal overlays, RTL, HiDPI) | Every snapshot records **canonical viewport coordinates** including full ancestor scroll + ancestor 2D transform matrix + overlay origin. Local FLIP transform is computed by multiplying by the **inverse of the destination's ancestor transform matrix**, never raw `(x, y)` subtraction. |
| **4** | **Live scroll while mid-flight** (user scrolls list while element is flying) | Generalize `NV_LAYOUT_FLAG_SCROLL_ONLY` synchronous `shift_by(dx, dy)` to all active FLIP & shared-element flights so moving scroll containers carry active flights smoothly without restarting springs. |
| **5** | **Mid-flight interruption & 3-way retargeting** (tap card A → mid-flight tap Back or tap card C) | Flights use **4 independent velocity-preserving `SpringState`s** `(cx, cy, width, height)` (not a 1D `0..1` scalar!), so mid-flight retargeting to a third location curves smoothly in 2D preserving exact `(vx, vy, vw, vh)`. On Web (zero `rAF`), read `animation.currentTime` → evaluate closed-form `SpringState::eval_at(t)` → recover exact `(pos, vel)` → launch replacement WAAPI animation! |
| **6** | **Interactive gesture scrubbing** (iOS/Android swipe-back dragging shared element + free 2D drag offset) | First-class `ScrubState { progress, drag_offset: (dx, dy) }` driven directly by `EdgeSwipeRecognizer` / `PanEvent`. On release, `release(vx, vy, commit)` seeds the 4-axis springs with exact finger velocity. On Web, `pointermove` scrubs `animation.currentTime` directly (zero `rAF`), and `pointerup` launches velocity-seeded analytical WAAPI keyframes. |
| **7** | **Source + Target content divergence** (compact card → rich hero banner) | Support both **`Morph`** (target only, source hidden) and **`CrossFade`** (source kept alive in `Presence`/route stack, both source & target fly along the exact same synchronized 4-axis trajectory with alpha-compensated cross-fade `opacity_src` ↔ `opacity_dst` so combined opacity never dips to 0.5). |
| **8** | **Duplicate IDs across sibling widgets** (two independent tab bars both using `"active-pill"`) | `LayoutGroup(id)` reactive context namespaces every descendant `layout_id` into `Key64::combine(group_key, local_key)`. Ownership stack ensures stacked routes (where previous screen stays mounted underneath) automatically hide covered owners (`opacity: 0`) and restore return flights on pop. |
| **9** | **Mount/unmount ordering & async Suspense mounts** | Two-phase commit matching: departing shared elements snapshot into a bounded LRU slab (`departed_ttl_ms`, default 150 ms for async routes; instant same-frame match for sync swaps), and matching runs post-layout (`on_layout`) so mount-before-unmount and unmount-before-mount behave identically. Unmatched mounts gracefully run their `entering` preset instead of flying from `(0, 0, 0, 0)`. |
| **10** | **First-frame flash (16 ms jump)** | **Native/Skia**: `on_layout` computes and seeds frame-0 FLIP overrides synchronously *before* `publish_scene` / `sync_commit`. **Web**: `MotionWebSystem` captures pre-commit `getBoundingClientRect()` snapshots, commits DOM, measures post-commit rects synchronously, and calls `element.animate(...)` before browser paint. Guaranteed 0-frame flash. |
| **11** | **Window resize / rotation / content reflow mid-flight** | If destination canonical rect changes while a flight is active, `on_layout` smoothly retargets the 4-axis springs to the new rect without resetting velocity or snapping. |
| **12** | **Hit-testing, focus, a11y & reduced motion** | Active overrides flow through `ScenePublishOverrides` so hit-testing tracks the live flying element; exiting/cross-fading ghosts are automatically `pointer-events: none` + `aria-hidden`. Under `prefers-reduced-motion`, shared flights degrade to instant snap or subtle 120 ms zero-movement cross-fade (`ReducedMotionSharedMode`). |

---

## 5. Pillar 3 — Zero-Rerender `MotionValue` Graph & Modifiers

### 5.1 Rust API (Reanimated + Motion Ergonomics)

```rust
let x = use_motion_value(0.0);
let scale = use_derived(move || interpolate(x.get(), &[-150.0, 0.0, 150.0], &[0.85, 1.0, 0.85], Clamp));
let bg = use_derived(move || interpolate_color(x.get(), &[-150.0, 0.0, 150.0], &[RED, SURFACE, GREEN]));
let smooth_x = use_spring(x, SpringSpec::snappy());

// Imperative physics & composable modifiers (Reanimated-style):
x.animate(with_spring(0.0, SpringSpec::bouncy()).with_velocity(vx));
x.animate(with_sequence([
    with_timing(20.0, 120, EasingCurve::EaseOut),
    with_delay(80, with_spring(0.0, SpringSpec::snappy())),
]));
x.animate(with_repeat(with_timing(360.0, 1000, EasingCurve::Linear), Repeat::Infinite, false));
x.animate(with_decay(DecaySpec::apple(), vx).clamp(-300.0, 300.0));
x.cancel();
```

### 5.2 Zero-Rerender Execution Architecture

- **Native & Skia**:
  - `MotionValue<T>` is a `Copy` handle (`MotionValueId(u32)`) into a flat, dense `MotionValueArena` hosted inside `MotionEngine`.
  - Binding `.motion_x(x)`, `.motion_scale(scale)`, `.motion_opacity(op)`, `.motion_bg(bg)` registers a zero-alloc `(NodeId, Channel, MotionValueId)` binding in `MotionEngine`.
  - Every frame, `MotionEngine` advances active tracks (springs, decays, timings, sequences, repeats) in topological order of derived DAG edges and writes directly into `ScenePublishOverrides` — **zero reactive `Signal` notifications, zero component re-renders, zero `NodeStore` commits, zero heap allocations**.
  - Reading `x.get()` inside a normal reactive effect is still supported (opt-in throttled/on-settle bridge), while compositor bindings stay 100% off the reactive graph.

- **Web (Pure CSS/WAAPI — Zero WASM `rAF` Loop!)**:
  - **Direct synchronous updates** (e.g., `x.set(dx)` inside `on_pan`): immediately patches the bound DOM element's inline transform/opacity/color (coalesced per event, zero `rAF` loop).
  - **Animated updates** (`with_spring`, `with_timing`, `with_decay`, `with_sequence`, `with_repeat`):
    - Compiles the exact analytical trajectory (plus any downstream `interpolate` / `interpolate_color` derived bindings!) into a bounded array of WAAPI `Keyframe`s (typically 24–64 stops via `SpringState::eval_at` / `DecayState::eval_at`) and launches `element.animate(keyframes, options)` on the browser compositor thread!
    - **Analytical Interruption**: Each active Web binding stores `(ActiveTrackSpec, start_time_ms, web_sys::Animation)`. If interrupted mid-flight (`x.set(...)` or `x.animate(new_target)`), we read `t = animation.current_time()`, evaluate the exact closed-form `(value, velocity) = track.eval_at(t)` in Rust, cancel the old WAAPI animation, and immediately either apply the live drag value or launch the next velocity-seeded WAAPI animation!
    - **Velocity tracking (`use_velocity`)**: Computed analytically from `track.eval_at(t).1` during WAAPI playback and via `VelocityTracker` during pointer drags — zero `rAF` loop needed!

---

## 6. Pillar 4 — Gesture-Driven Physics & Choreography

### 6.1 Gesture Integration (Composing with `docs/design/composable-gestures.md`)

Because `packages/modules/gestures` delivers zero-alloc `PanEvent`, `PinchEvent`, `RotateEvent`, `SwipeEvent`, and `EdgeSwipeRecognizer` events with exact `(translation, delta, velocity)`:

- **Declarative `.drag(...)` modifier** on any `Node`:
  - `DragConfig`: axis (`X` | `Y` | `Both`), `constraints: DragBounds` (pixel bounds or parent-relative), `elastic: f32` (backed by `RubberBandSpec`), `momentum: Option<DecaySpec>`, `snap_points: &[f32]` (projects stopping position via `DecaySpec::projected_distance(v)` and launches a velocity-preserving `SpringSpec` to the nearest snap point!), `bind_x: MotionValue<f32>`, `bind_y: MotionValue<f32>`.
  - Unlocks iOS-grade **bottom sheets with detents**, **swipe-to-delete list rows**, **Tinder/card stacks**, **draggable drawers**, and **pinch/pan/rotate photo viewers** in ~10 lines of Rust!
- **Interactive Shared-Element Back Scrubbing**:
  - Connects `EdgeSwipeRecognizer` directly to `SharedElementFlight::scrub(progress, (dx, dy))` and `release(vx, vy, should_pop)`.

### 6.2 Choreography (`Timeline`, `stagger`, Variants)

- **`stagger(delay_ms, StaggerFrom::First | Last | Center | Index(i))`**: Computes per-child delay offsets for list entrances and transitions.
- **`Timeline`**: Imperative multi-target orchestration (`timeline.to(node_a, ...).with(node_b, ...).then(node_c, ...).play()`), running on `MotionEngine` (native/Skia) or synchronized WAAPI `startTime` (Web).
- **Thin `Motion` & `Presence` View Wrappers**: Built directly over the modifier primitives (`NodeMotionExt`):

```rust
// Style-first + composable modifiers (zero wrapper nodes):
view! {
    Node(style: tw!("rounded-xl bg-surface transition-all spring-snappy starting:opacity-0 starting:scale-95"))
        .layout()
        .layout_id("card-hero")
        .entering(FadeIn::new().spring(SpringSpec::snappy()))
        .exiting(FadeOut::new().duration_ms(160))
        .motion_x(drag_x)
}

// Thin Presence + LayoutGroup wrappers for conditional/keyed choreography:
view! {
    LayoutGroup("gallery") {
        Presence(mode: PresenceMode::PopLayout) {
            Show(when: is_open) {
                DetailCard() // contains .layout_id("photo-42")
            }
        }
    }
}
```

---

## 7. Incremental Implementation Roadmap & Verification Plan

Each pillar ships as small, independently landable, verified slices:

### Pillar 1 — Unified Engine, `@keyframes` & `@starting-style`
- **Slice 1A** (shipped): shared `nativeview_motion::engine` channel state machine (`ChannelAnim`, `NodeChannels`, `RectChannels`) under `DeclarativeMotionTickHook` and `nativeview-motion-skia::MotionDriver` (Skia mid-flight spring velocity preservation, hook↔driver trajectory parity tests, `CountingAlloc == 0` guards).
- **Slice 1B** (shipped): `AnimationSpec` / `KeyframeStep` / `Animations` (`nv.res.animations`) in `nativeview_motion::keyframes`, `tw!` `animate-{spin,pulse,bounce,ping}` playback, `engine::KeyframePlayer` stepping shared by the hook and Skia `MotionDriver`, and Web `@keyframes` compilation (`nativeview-motion-web::compile_animations`).
- **Slice 1C** (shipped): automatic `@starting-style` (`StartingPose` on `nv.motion`; Web `@starting-style` rule, native/Skia frame-0 entry in `on_commit` / `after_commit`), `NodeMotionExt` modifiers (`feature = "view"`), and the motion showcase keyframes card. Remaining live dogfooding on macOS/iOS/Android/Flutter is tracked in `docs/BACKLOG.md`.

### Pillar 2 — `Presence`, Universal FLIP & 100%-Correct Shared Element Transitions
- **Slice 2A** (shipped): `Presence` (`Sync` / `Wait` / `PopLayout`) + re-entry interruption + entering/exiting presets (`Fade`, `Slide`, `Zoom`, `Scale`, custom pose / `Keyframe`) on Native/Skia & Web WAAPI `animation.finished`.
- **Slices 2B + 2C** (shipped on the native hook, Skia, and Web WAAPI; the router `Hero` rebase is pending): `nativeview_motion::projection` — `LayoutProjection` on `nv.motion`, `ProjectionEngine` (`engine` / `observe` / `flight` / `resolve` / `scale_correct` / `shared`), `LayoutGroup` + `NodeMotionExt::layout*` modifiers, driven by `DeclarativeMotionTickHook` and `MotionDriver`; `nativeview-motion-web::projection` runs the same engine on `getBoundingClientRect()` boxes from the backend's new `WebTableSystem::{before_live_commit, after_live_commit}` frame hooks and plays it as `element.animate(...)`. Limits are listed in `docs/BACKLOG.md`.
- **Slice 2D** (shipped on Skia and the Web): the showcase in `packages/modules/motion/example` — `Presence` card (`Sync` / `Wait` / `PopLayout`, Fade / Slide / Zoom, mid-exit re-entry, keyed chips with FLIP neighbors), shared elements card (clipped scrolling photo strip → detail card with `ClipMorph`, `PreserveAspect` badge, Morph / CrossFade; three-tab pill with A → B → C interruption; FLIP reorder) — with CPU Skia pixel tests (`tests/skia/showcase.rs`: frame-0 no flash, clip escape, continuous retarget, re-entry identity) and a headless Chrome tour (`tests/wasm_browser/cards.rs`: `:popover-open` on frame 0, zero `requestAnimationFrame`). Dogfooding added `SharedLayer::InPlace`: a tab indicator flies in place (stacking order and ancestor clips kept) instead of in the top layer, so it stays under its labels. The Kitchen Sink Motion section has an animation card exercised on the Skia shell (`hosts/skia-shell/src/window/kitchen_sink/motion.rs`). Native C-ABI hosts and swipe-back scrubbing in the showcase are open in `docs/BACKLOG.md`.

### Pillar 3 — Zero-Rerender `MotionValue` Graph & Modifiers
- **Slice 3A** (shipped): Analytical `SpringState::eval_at` & `DecayState::eval_at` + WAAPI stop sampler in `nativeview-physics`.
- **Slice 3B** (shipped): `nativeview_motion::value` — `MotionValue<f32>` / `MotionValue<ColorRgba>`, `MotionValues` arena, `use_motion_value`, `use_spring`, `use_derived_scalar` / `use_derived_color`, `use_velocity`, `interpolate`/`interpolate_color`, and `with_spring`/`with_timing`/`with_decay`/`with_delay`/`with_sequence`/`with_repeat`/`with_clamp` (inline `MotionAnimation`, closed-form `ActiveAnimation::eval_at`), `MotionValueTickHook` (native) and `MotionValueSkiaHook` (Skia), `CountingAlloc == 0`.
- **Slice 3C** (shipped): `nativeview_motion_web::waapi_value` — WAAPI compiler (`compile_waapi_track`), `interrupt_at` from `currentTime`, and the `wasm32` driver (`install_motion_value_driver`), verified in headless Chrome with zero `requestAnimationFrame` calls. Resting values are held by zero-duration WAAPI animations instead of inline styles (the backend owns `style`), and transform channels animate registered `--nv-mv-*` custom properties. Follow-ups are tracked in `docs/BACKLOG.md`.

### Pillar 4 — Gesture-Driven Physics & Choreography
- **Slice 4A** (core shipped): `nativeview_motion::drag` — `DragConfig` / `DragController` (axes, `DragBounds`, `RubberBandSpec` resistance with exact inverse on re-grab, velocity-preserving bounce-back, `DecaySpec::projected_distance` snap points, momentum springing into bounds, reduced motion), `DragController::handle_pan` + `DragConfig::pan_config` (feature `gestures`), `.drag(..)` on `Node` (features `view` + `gestures`), and `EdgeSwipeScrubController` / `.edge_swipe_scrub(..)` turning `EdgeSwipeRecognizer` events into `ProjectionCommand::{Scrub, ReleaseProgress}`. Pinch / rotate drivers and live dogfooding are tracked in `docs/BACKLOG.md`. Original plan: `.drag(...)` modifier wiring `packages/modules/gestures` (`Pan`/`Pinch`/`Rotate`/`Swipe`/`EdgeSwipe`) + `RubberBandSpec` + `DecaySpec` snap-point projection into `MotionValue`s and Shared Element scrubbing.
- **Slice 4B** (shipped on Skia and the Web): `nativeview_motion::choreography` — `stagger` / `StaggerSpec` and `Timeline` (`to` / `with` / `at` / `wait` / `stagger_to`, durations from the player's own resolver, same-value steps folded into one `with_sequence`). No separate `Motion(...)` wrapper: `Motion` is the `nv.motion` table type, and `Node` + `NodeMotionExt` already attach every modifier to the node itself. The showcase's drag / `Timeline` card (rubber-banded knob with momentum detents and a derived tint; six bars on a staggered `Timeline` with Play / Stop) and the Kitchen Sink animation card are verified on CPU Skia, the Skia shell, and headless Chrome.

---

## 8. Mechanical Invariants to Add

- `[INV:motion-single-engine]`: `nativeview-motion-skia` delegates declarative/keyframe/FLIP channel evaluation to `nativeview-motion`'s shared engine (no second physics/transition state machine).
- `[INV:motion-web-zero-raf]`: `packages/modules/motion/web` contains zero `request_animation_frame` calls (pure CSS/WAAPI + event-driven completion only).
- `[INV:motion-zero-alloc-120hz]`: `CountingAlloc == 0` verified across steady-state active transitions, keyframes, FLIP layout, shared-element flights, and `MotionValue` ticks (and `TickDemand::Idle` once settled).
- `[INV:shared-element-zero-flash]`: Frame-0 publish immediately after `layout_id` swap emits the exact inverted source geometry before first paint on both native/Skia and Web.
