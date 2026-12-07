# Pluggable & Composable Engine Architecture

This document defines the unified, zero-overhead pluggability architecture for `native-view-engine`, establishes guardrails against over-abstraction, ranks the highest-leverage seams across core, backends, modules, and framework crates, and specifies **Rank 1 (Shared Physics Primitives + Pluggable/Composable Scroll Physics)**.

---

## 1. The 5-Tier Zero-Overhead Pluggability Model

Every pluggable subsystem in `native-view-engine` maps onto one of five patterns that preserve `[INV:zero-overhead-component-dispatch]`, zero per-node heap fields, and `CountingAlloc == 0` on hot paths:

| Tier | Mechanism | Steady-State Cost | Use When | Live Examples |
| --- | --- | --- | --- | --- |
| **T1. Pure Math & Primitives** | Small `Copy` spec structs + closed-form/ODE solvers (`packages/core/physics`, zero deps, zero heap) | `0` alloc, inline | Multiple modules/engines share identical math (`SpringSpec`, `DecaySpec`, `RubberBandSpec`, `SmoothWheelSpec`, `VelocityTracker`, `EasingCurve`) | `nativeview-physics` (deduplicating `motion`, `scroll-physics`, `ui` tokens & `bottom_sheet`) |
| **T2. Per-Node Sparse `NvTable` + `SlotRegistry`** | Optional sparse word table + `[Option<Arc<dyn T>>; 128]` + `u128` mask | `0 B` on plain nodes; 1 bit-test when empty | Per-node/per-container opt-in overrides or leaf capabilities | `SkiaTableSystem`, `WebTableSystem`, `LeafMeasureHook`, `DragPayloadContributor`, `nv.scroll_physics` |
| **T3. Surface-Level Engine Traits** | Core trait + zero-cost default + `Box<dyn E>` (`Dyn*`) escape hatch | `0` cost on default; 1 indirect call when swapped | Interchangeable whole-surface engines with internal state (no viral `<L, P, F>` generics) | `StoreLayoutEngine` + `DynLayoutEngine` (Taffy ↔ Yoga), `TextMeasurer`, `ScrollPhysicsEngine`, `FocusTraversalPolicy` |
| **T4. Composable Decorators & Bitmask Pipelines** | Parent-chaining value/trait decorators + `u64`/`EventSet`-gated runtime chains | Idle: 1 load + branch; active: `O(active)` | Layered behavior composition (`Snap(Bouncing(Default))`), unified animation/vsync ticking, input interception, gesture arena | `FrameTickRegistry`, `InputInterceptor`, `DefaultAction`, `ScrollBehavior` decorators |
| **T5. Host Services, Codecs & Cross-Host Registries** | `ServiceSlots`, `nv_policy!`, `SceneFacts`, Direct-FFI, unified `ComponentRegistry` | `O(1)` slot lookup / 0-copy slab | Decoders, asset/font loaders, memory-pressure eviction hub, cross-language host registries | `ServiceSlots`, `ResourceDecoder` / `AssetSource` chains, `host-cxx::ComponentRegistry`, `MemoryPressureHub` |

---

## 2. Guardrails: What Must Stay Hardcoded in Core

Per `[INV:extension-point-has-consumers]` (every extension point requires `>= 2` real consumers) and cross-host conformance invariants, do **not** abstract these:

1. **CSS 2.1 Appendix E `StackingPlan` CSR build** (`packages/core/layout/src/scene/stacking/`): deterministic paint/hit-test parity depends on one 0-alloc CSR layout.
2. **Top-layer close-request & light-dismiss semantics** (`[INV:close-request-single-path]`, `[INV:top-layer-policy-conformance]`): HTML CloseWatcher and `hide popovers until` parity across 6 host languages; custom handlers plug in *after* #0 via `InputInterceptor`/`DefaultAction`.
3. **`LaidOutScene::commit_frame_with` fixed-point phase ordering** (`sync -> layout -> scroll -> after_layout -> overlays -> focus -> re-scroll/re-overlays`): middleware reordering would reintroduce 1-frame overlay/scroll/focus lag.
4. **Core `StyleCascade` base tier order (`base -> @media -> @container -> state`)** (`[INV:single-style-cascade]`): must match Web CSS `@layer` precedence.
5. **CSS Scroll Anchoring Level 1 (`scroll/anchor.rs`) & `InteractionTracker` pseudo-state bitmasks (`tracker.rs`)**: 120 Hz zero-alloc hot paths with one canonical spec algorithm.
6. **Flat `NvSceneView` / `SceneFacts` C ABI publication** (`[INV:single-scene-abi]`, `[INV:scene-facts-registered]`): preserves zero-copy pointer validation and O(1) generated `SceneReader`s across 5 host languages.

---

## 3. Ranked Pluggability Roadmap (Ranks 1–7)

| Rank | Seam | Tier(s) | Live Evidence & Unlock |
| --- | --- | --- | --- |
| **1** | **Shared Physics Primitives (`packages/core/physics`) + Pluggable Scroll Physics (`ScrollPhysicsEngine` + `packages/modules/scroll-physics`)** | T1, T2, T3, T4 | Eliminates 3× spring/velocity duplication (`motion`, `core/layout`, `ui`), removes Skia-only scroll physics from `nativeview-layout` / `nativeview-runtime` (`InstantScrollPhysics` default), activates `Scroll::paging`, and enables interchangeable physics engines, composable decorators, and per-container overrides. |
| **2** | **Runtime `InputChain` (`InputInterceptor` / `DefaultAction`) + Unified `FocusTraversalPolicy`** | T3, T4 | `SurfaceRuntime` hardcodes only `CloseRequestAction` (blocking `shortcuts`/`tv` on the 8 native hosts); Tab order is duplicated 6× across hosts (`skia-desktop` skips `visibility: hidden` + modal inertness). Unifies Tab, TV spatial D-pad (`modules/tv`), roving groups (`framework/ui`), and virtualized-list focus recovery. |
| **3** | **Unified `FrameTickRegistry` + `FrameWaker` + `VsyncPacer`** | T3, T4 | Unifies 4 disparate tickers (`FrameTickRegistry` with unwired `waker()` in `SurfaceRuntime`, `SkiaFrameHooks`, GTK/Qt/Win hardcoded 1000 ms timers, SwiftUI `isTimeVarying`); extracts `VsyncPacer` from macOS-only `CVDisplayLink` for DXGI/DWM and Wayland `wl_surface.frame`. |
| **4** | **Unified `MemoryPressureHub` + `ResourceDecoder` / `AssetSource` (`packages/core/resources`)** | T5 | Replaces manual `trim_memory` fan-out across 6+ crates/hosts with `MemoryTrimParticipant`; generalizes `SlabLru` async worker/decoder/fetcher beyond `modules/image` for AVIF/JXL/Lottie/font/HTTP/bundle loaders. |
| **5** | **Multi-Pointer Tracking, Core-Routed Raw Pointers & Gesture Arena** | T4, T5 | Only Skia drives `InteractionTracker` today (single capture slot, a second finger steals `:active`, `:hover`/`:active` dead on 9 hosts, 4 hand-copied slops, dead `LongPress`, host-less `GestureArbitrator`). Fixed `[PointerSlot; 10]` W3C-capture `PointerTable`, one `SurfaceRuntime` pointer-resolution stage fed by untargeted `RAW_POINTER` samples, `nv_policy!` + live-OS `NvGestureSettings`, then a closed Flutter-style arena (`Tap`/`CapturePan`/`ScrollDrag`/`ContextMenu`) with fling handoff to `apply_scroll_chain` (§7). |
| **6** | **Complete Under-Wired `SlotRegistry` Seams & Multi-Extension `TypedStyle`** | T2 | Wire `LeafMeasureHook` into `RuntimeBuilder` + `YogaLayoutEngine` for replaced elements, host `DragPayloadContributor` on `LaidOutScene`/`SurfaceRuntime`, replace ad-hoc `has_plugin_fg` closure with `LeafHitTestHook`, and upgrade `TypedStyle::extension` from single-slot `Option` to inline `One \| Many`. |
| **7** | **Text Shaper / Custom `FontSource` + Abstract 2D Renderer Seam (`nativeview-compositor`)** | T3, T5 | `CompositorScene` + `ReplaySink` (`backends/skia/src/retained/replay/mod.rs`) already have **zero `skia_safe` imports**. Promoting them into a Skia-free compositor + `Canvas2D`/`FramePresenter` unlocks Vello/WGPU/tiny-skia/Impeller; adding `FontSource` + baseline/caret metrics on `TextMeasurer` unlocks `@font-face` and swappable shapers. |

---

## 4. Rank 1 Specification: `packages/core/physics` & Pluggable Scroll Physics

### Slice P1a — `packages/core/physics` (`nativeview-physics`) & Solver Deduplication

Create a zero-dependency, zero-allocation core crate `packages/core/physics` (`nativeview-physics`, `Copy` value types, `f64` internal precision for closed-form ODEs, `f32` API surfaces):

- **`SpringSpec` & `SpringState`**: stiffness, damping, mass, settle position/velocity epsilons; closed-form analytical stepping for under-damped (`zeta < 1`), critically-damped (`zeta == 1`), and over-damped (`zeta > 1`), plus convenience constructors (`from_omega(omega)` for critically damped, `from_damping_ratio(ratio, response)`, `snappy()`, `gentle()`, `bouncy()`).
- **`DecaySpec` & `DecayState`**: exponential decay (`deceleration_per_ms`, `stop_velocity_eps`, `max_velocity`) with closed-form `step(dt_s)`, `projected_distance(velocity)`, and `initial_velocity_for_distance(distance)` (used by snap-target projection!).
- **`RubberBandSpec`**: Apple-style asymptote resistance (`c`, `min_viewport`) with exact `forward(raw, viewport)` and `inverse(visual, viewport)`.
- **`SmoothWheelSpec`**: exponential easing (`tau_s`, `stop_eps`) with closed-form `step(pos, target, dt_s)`.
- **`VelocityTracker` & `VelocityTrackerConfig`**: zero-alloc `Copy` EMA velocity estimator (`alpha`, `pause_reset_ms`, `max_velocity`, `record(delta, now_ms)`, `velocity()`, `reset()`).
- **`CubicBezier` & `EasingCurve`**: standard CSS/UI cubic-bezier solver (`evaluate(t)`, presets `linear`, `ease`, `ease_in`, `ease_out`, `ease_in_out`).

**Deduplication in P1a:**
- `packages/modules/motion/src/{spring.rs, easing.rs}` delegates to / re-exports `nativeview_physics` primitives (zero duplicated ODE formulas).
- `packages/framework/ui/src/theme/tokens.rs` reuses `nativeview_physics::{CubicBezier, SpringSpec}` (or clean conversions with zero duplicated structs).
- `packages/framework/ui/src/components/overlays/bottom_sheet.rs` replaces ad-hoc `SheetDragState` velocity math with `nativeview_physics::VelocityTracker`.

### Slice P1b — Core `ScrollPhysicsEngine` Seam + `packages/modules/scroll-physics`

#### Core Contract (`packages/core/layout/src/scene/scroll/`)
Keep only container state, extents, chaining, anchoring, `scroll_into_view`, `normalize_shift_wheel`, `ScrollInputKind`, `ScrollTouchPhase`, `ScrollTimestampMs`, and a zero-alloc trait:

```rust
pub trait ScrollPhysicsEngine: Send {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        dy: f32,
        kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    );
    fn on_gesture_end(
        &mut self,
        store: &NodeStore,
        scroll: &mut ScrollOffsets,
        now_ms: ScrollTimestampMs,
        cancelled: bool,
        out_visual: &mut Vec<NodeId>,
    );
    fn step(
        &mut self,
        store: &NodeStore,
        scroll: &mut ScrollOffsets,
        dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool;
    fn overscroll(&self, node: NodeId) -> (f32, f32);
    fn has_active(&self) -> bool;
    fn cancel_node(&mut self, node: NodeId);
    fn prune_missing(&mut self, store: &NodeStore);
    fn set_reduced_motion(&mut self, reduced: bool);
    fn set_synthetic_momentum(&mut self, enabled: bool);
}
```

- **Default in `LaidOutScene`**: `InstantScrollPhysics` (zero-size ZST, `0 B` memory, `0` physics overhead for `nativeview-runtime`, `HeadlessBackend`, and all OS-native hosts).
- **Installation**: `LaidOutScene::set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>)` and `SkiaBackend::set_scroll_physics(...)` (no viral second generic on `LaidOutScene<L>` or `SkiaBackend<L>`).
- **Chaining stays unified in `core/layout`**: `apply_scroll_chain` resolves ancestor `Scroll::axes` + `OverscrollBehavior::{Auto, Contain, None}` and delegates per-axis consumption/overscroll/ballistics cleanly to the active `ScrollPhysicsEngine` with zero steady-state allocations.

#### Standalone Module (`packages/modules/scroll-physics` / `nativeview-scroll-physics`)
1. **Whole-Engine Swappability**: Any custom engine (closed-form analytical, RK4/semi-implicit Euler, Flutter `Simulation`, external physics library) implements `ScrollPhysicsEngine` directly.
2. **Zero-Alloc `PooledScrollPhysics<B: ScrollBehavior>`**: Fixed-cap (`MAX_ACTIVE_SCROLL_ENTRIES = 16`), `Copy` active pool (`0 B` on idle containers, `CountingAlloc == 0`) with gesture latching, so composable behaviors don't reimplement pooling or latch expiry.
3. **Composable `ScrollBehavior` Decorators**:
   - **Boundary**: `ClampBoundary`, `RubberBandBoundary(RubberBandSpec)`
   - **Fling**: `ExponentialDecayFling(DecaySpec)`, `NoFling`
   - **Return & Snap**: `SpringReturn(SpringSpec)`, `PageSnap` (snaps to multiples of viewport width/height, honoring `Scroll::paging`), `FixedExtentSnap { item_extent, leading_offset }`, `DetentSnap` (for sheet/carousel stops)
   - **Wheel**: `SmoothWheel(SmoothWheelSpec)`, `InstantWheel`
   - **Combinator & Presets**: `ComposedScrollBehavior<Boundary, Fling, Snap, Wheel>` + `ScrollPhysicsPreset::{apple(), android(), windows(), linux(), platform_default()}` (installed by default in `SkiaBackend` / `skia-desktop`).
4. **Per-Container Sparse Table Overrides (`nv.scroll_physics`)**:
   - `#[derive(NvTable)]` sparse table `ScrollPhysics` (`name = "nv.scroll_physics"`, `0 B` on containers without overrides), attachable via `nv_table:` on any `scrollview` (`VirtualList`, horizontal paging carousel, sheet):
     - `boundary: ScrollBoundaryMode` (`Inherit | Clamp | Bounce`)
     - `snap_mode: ScrollSnapMode` (`Inherit | None | Page | FixedExtent`)
     - `snap_extent: f32` (for `FixedExtent`, `0.0` = viewport)
     - `deceleration_per_ms: f32` (`0.0` = inherit)
     - `spring_omega: f32` (`0.0` = inherit)
     - `wheel_smooth_tau: f32` (`< 0.0` = inherit, `0.0` = instant)
   - `PooledScrollPhysics` reads optional `store.try_row::<ScrollPhysics>(node)` (and `Scroll::paging` fallback) on the active container in `O(1)` with `0` allocations — allowing e.g. a horizontal `PageSnap` carousel inside a `Bounce` vertical feed!

### Verification Requirements for Rank 1
- `CountingAlloc == 0` tests on warm scroll delta, active physics step, per-container override lookup, and idle settle.
- Criterion benchmarks in `packages/core/physics` and `packages/modules/scroll-physics`.
- End-to-end tests proving:
  1. Platform presets (`apple`, `android`, `windows`, `linux`) preserve existing parity & macOS native-momentum rules.
  2. Composable behavior stacking (`RubberBand + ExponentialDecay + PageSnap`) and nested per-container overrides (`PageSnap` carousel inside `RubberBand` vertical list).
  3. Full engine interchangeability via a completely independent custom `ScrollPhysicsEngine` implementation (e.g. RK4 / spring-damper integrator) plugged into `LaidOutScene` / `SkiaBackend`.
  4. `nativeview-runtime` and `HeadlessBackend` run cleanly with zero-cost `InstantScrollPhysics` default.
  5. `cargo run --locked -p nativeview-cli -- codegen abi --check`, `progress check`, `[INV:publish-closure-clean]`, and `arch-invariants` green.

---

## 5. Rank 2 Specification: Unified `FocusTraversalPolicy` & Runtime `InputChain`

Rank 2 lands in two slices (`P2a` + `P2b`), eliminating 6× duplicated host Tab walks and unlocking module-driven input interception / post-dispatch default actions across all native hosts with `CountingAlloc == 0`.

### Slice P2a — Unified `FocusTraversalPolicy`, `SpatialFocusPolicy`, and `NvRuntimeApi::focus_traverse`

- **Single-Source Focus ABI (`packages/core/abi/src/runtime/focus.rs`, `vtable.rs`)**:
  - `NV_FOCUS_DIR_{NEXT,PREV,UP,DOWN,LEFT,RIGHT,FIRST,LAST}`, `NV_FOCUS_TRAVERSE_{NONE,NO_WRAP,SCROLL_INTO_VIEW,MASK}`, `NV_FOCUS_TRAVERSE_OUT_{TRAPPED,SCROLLED,WRAPPED}`, and typed `#[repr(u8)] FocusMove`.
  - Appended owner-thread C ABI slot `NvRuntimeApi::focus_traverse` (emitted across C/C++/Swift/Java/Dart/TS).
- **Core Seam (`packages/core/layout/src/scene/focus_traversal/`)**:
  - `FocusTraversalPolicy` trait (`Send`), zero-sized default `TabOrderPolicy`, and reusable `FocusTraversalScratch` on `LaidOutScene`.
  - Single pruned active-scope DFS handling global positive `tab_index` stable sorting, CSS `visibility: hidden` inheritance with `visibility: visible` restoration, `display: none` / closed-overlay / disabled pruning, unconditional modal trapping (ignoring `NO_WRAP`), and optional `SCROLL_INTO_VIEW`.
- **TV Spatial Decorator (`packages/modules/tv/src/spatial_policy.rs`)**:
  - `SpatialFocusPolicy<Inner = TabOrderPolicy>` delegates sequential moves (`Next`/`Prev`/`First`/`Last`) to `Inner` and routes directional moves (`Up`/`Down`/`Left`/`Right`) through `SpatialFocusEngine` with per-node group/neighbor overrides (`SpatialFocusOverrides`) and `on_scene_commit` pruning.
- **All-Platform Host Adoption**: `skia` / `skia-desktop`, `host-cxx` + `gtk` / `qt` / `windows`, `apple` / `swiftui`, `host-java` / `android-shell` / `android` / `compose`, and `host-dart` / `flutter` all route Tab traversal through `focus_traverse`, deleting duplicated host Tab-order loops.

### Slice P2b — Runtime `InputChain`, `UNCONSUMED_KEY`, `dispatch_events_ex`, and Module Adapters

- **Zero-Alloc Priority `InputChain` (`packages/core/engine/src/ext/input/`)**:
  - Explicit `InputPriority(i16)` bands (`HIGH = 100`, `NORMAL = 0`, `LOW = -100`) maintaining stable `(priority DESC, id ASC)` slot ordering across `push_with_priority`, `remove`, and re-entrant `run_shared` (`take_next` / `restore`).
  - Cached union `combined_kinds: InputKinds` (`kinds_mask()`) enabling O(1) fast-exit before touching slots.
- **Unconsumed-Key & Disposition C ABI (`packages/core/abi`, `engine`, `arch-invariants`)**:
  - `NV_DISPATCH_RESULT_UNCONSUMED_KEY = 1 << 2` (`DispatchResult::UNCONSUMED_KEY`, `from_parts`, `is_unconsumed_key`).
  - Single-source `NV_INPUT_DISPOSITION_{PASS_THROUGH,CONSUMED,CONSUMED_PREVENT_DEFAULT}` + typed `NvInputDisposition` and appended owner-thread C ABI slot `NvRuntimeApi::dispatch_events_ex(handle, batch, out_changed, out_disposition)`.
  - Default `take_unconsumed_key(&mut self) -> bool { false }` on `RuntimeApp`, `NvApp`, and `DesktopApp`, forwarded through `ReactiveRuntimeApp`, `ReactiveSurfaceApp`, `ReactiveMultiSurfaceNvApp`, `HotAppInstance`, `HotAppSlot`, `NvAppAdapter`, `CAbiAppAdapter`, `RuntimeAppDesktopBridge`, and `export_nv_app!`, mechanically enforced by `check_close_request_forwarding` (`[INV:close-request-single-path]`).
- **Zero-Alloc `SurfaceRuntime` Input Pipeline (`packages/core/runtime/src/input/{mod.rs,dispatch.rs}`)**:
  - Reuses `for<'a> InputInterceptor<RuntimeInputCtx<'a>>` and `for<'a> DefaultAction<RuntimeInputCtx<'a>>` directly (`[INV:extension-point-has-consumers]`).
  - Four-stage funnel: (1) pointer norm annotation, (2) O(1) mask-gated zero-copy pass-through pre-dispatch interceptors, (3) app dispatch + static `#0 CloseRequestAction` ALWAYS ahead of dynamic `DefaultAction`s `#1..N` (`[INV:close-request-single-path]`), and (4) single non-recursive synthetic follow-up dispatch (`synthetic_out`). Pass-through `cx.prevent_default = true` promotes `out_disposition` to `ConsumedPreventDefault`.
  - Thin `dispatch_events_ex` wrappers exposed in `host-cxx`, `swiftui`, `host-java` + `android-shell` JNI, and `host-dart`.
- **Production Module Consumers & `skia-desktop` Fix**:
  - `nativeview-shortcuts` (`feature = "runtime"` so `nativeview-ui` / `widgets-appex-lean-dag` keep zero `taffy` dependency): `ShortcutsRuntimeInterceptor` synced on `(store.instance_id(), store.commit_epoch())` changes, returning pass-through with `cx.prevent_default = true`.
  - `nativeview-tv`: `TvRuntimeInput` implementing both `InputInterceptor` (D-pad spatial focus + synthetic `Blur`/`Focus`, `Select`/`Enter` synthetic `Press`, respecting `IN_TEXT_INPUT` / `COMPOSING`) and `DefaultAction` (post-`#0` `Back` / `Escape` fallback).
  - `skia-desktop`: sets `EventFlags::IN_TEXT_INPUT` before `intercept_key_down`, assigns explicit `InputPriority` bands to built-in key interceptors, and exposes `push_key_interceptor_with_priority`.

---

## 6. Rank 3 Specification: Unified `FrameTickRegistry`, `FrameWaker`, `VsyncPacer` & All-Platform Host Pacing

Rank 3 lands in two slices (`P3a` + `P3b`), eliminating always-on idle frame callbacks, hardcoded `dt_s = 0.0f` ticks, and macOS-only vsync coupling so every host paces `Idle`, `NextFrame`, and `AfterMs(ms)` identically with `0%` idle CPU and `CountingAlloc == 0`.

### Slice P3a — `TickDemand`, `FrameTickRegistry`, Wired `FrameWaker` / `SlotWaker`, and `NvRuntimeApi::tick_ex`

- **Core Frame Pacing (`packages/core/engine/src/frame/`)**:
  - `TickDemand` (`Idle | NextFrame | AfterMs(u32)`) with monoid merge (`NextFrame` > `AfterMs(min)` > `Idle`), `TickPriority(i16)` bands (`HIGH = 100`, `NORMAL = 0`, `LOW = -100`), `FrameTickHook`, and `FrameTickRegistry` (`run_all` returning aggregate `TickDemand` in stable `(priority DESC, id ASC)` order, `CountingAlloc == 0`).
  - Wired `FrameWaker` / `SlotWaker` backed by an `Arc<WakeBridge>` so background/async hooks wake the host event loop without polling.
- **Single-Source C ABI (`packages/core/abi`, `packages/core/runtime`)**:
  - `NV_TICK_DEMAND_{IDLE,NEXT_FRAME,AFTER_MS}`, `#[repr(C)] NvTickOutcome { changed, demand, next_tick_ms, flags }`, and owner-thread slot `NvRuntimeApi::tick_ex(handle, dt_s, now_ms, out_outcome)` emitted across C/C++/Swift/Java/Dart/TS.
  - `SurfaceRuntime::tick_ex` combines scroll physics, `FrameTickRegistry`, and active animations into one `NvTickOutcome` and exposes thin bindings across `host-cxx`, `swiftui`, `host-java`/`android-shell`, and `host-dart`.

### Slice P3b — Pluggable `VsyncPacer` & All-Platform Host Pacing Unification

- **Core `VsyncPacer` Extension Point (`packages/core/engine/src/ext/vsync.rs`)**:
  - `wasm32`-clean `pub trait VsyncPacer: Send` (`set_active`, `is_active`, `on_tick_received`, `next_deadline_us`, `interval_us`), plus portable `TimerVsyncPacer` and zero-alloc `ManualVsyncPacer` / `ManualVsyncHandle` for deterministic tests (`[INV:extension-point-has-consumers]`: `skia-desktop` + `web-runtime`).
- **Desktop Skia (`packages/backends/skia-desktop/src/surface/vsync/`)**:
  - Split `vsync` into `mod.rs`, `macos.rs` (`CADisplayLink` macOS 14+ / `CVDisplayLink` < 14), `windows.rs` (portable parkable `Condvar` `VblankWorkerPacer` + `dwmapi` `DwmFlush` / `DwmGetCompositionTimingInfo`), and `linux.rs` (`WaylandWinitPacer` + `TimerVsyncPacer` fallback for X11/headless), preserving `SurfaceWindow::vsync_pacer` strictly before `window` (`[INV:gpu-context-loss-drop-order]`).
  - Added `DesktopWindowHost::{set_vsync_pacer_factory, set_window_vsync_pacer}` and unified `DesktopSession` (`FrameTickRegistry` + `FrameWaker` + `TickDemand`) so `Idle` → `ControlFlow::Wait`, `NextFrame` → active `VsyncPacer`, `AfterMs(ms)` → `ControlFlow::WaitUntil`.
- **Web / WASM (`packages/backends/web-runtime`)**:
  - Added `RafVsyncPacer: VsyncPacer` driving `requestAnimationFrame` on `NextFrame`, cancellable one-shot `setTimeout` on `AfterMs(ms)`, and zero timers on `Idle`/suspended/unmount, wired to `WebAppSession`'s `FrameTickRegistry`.
- **All-Platform Native Host Pacing**:
  - `host-cxx`: added `nv::host::FrameClock` (`steady_clock`, `0.1f` clamp, `now_ms`) and updated `HostSession::pump()` to call `tick_ex` and record `last_tick_outcome()`, fixing `dt_s = 0.0f` across GTK, Qt, and Windows in one place.
  - `gtk`: `NvGtkHost` arms `gtk_widget_add_tick_callback` only on `NEXT_FRAME` (returning `G_SOURCE_REMOVE` otherwise), uses one-shot `g_timeout_add` for `AFTER_MS`, and tracks resize via `GdkSurface::layout` (0% idle CPU).
  - `qt`: `QtHost` paces `NEXT_FRAME` via screen-refresh single-shot `QTimer`, `AFTER_MS` via one-shot `QTimer`, and stops on `IDLE`.
  - `windows`: `NvWinHostWindow` paces `kTickTimerId` via `DwmGetCompositionTimingInfo` (16 ms fallback) on `NEXT_FRAME`, `SetTimer(ms)` on `AFTER_MS`, and `KillTimer` on `IDLE`.
  - `apple` & `swiftui`: aligned `dt` clamp to `0.1s` and upgraded `NvAppleComponentHost` (`CADisplayLink` + GCD one-shot timer) and `NvSurfaceController` (display-paced + one-shot `DispatchSourceTimer`) to `tick_ex`.
  - `host-java`, `android` & `compose`: added `FrameScheduler`, aligned `MAX_TICK_SECONDS` to `0.1f`, wired `RuntimeSurface` to `NativeRuntime.tickEx`, and bound Android `Choreographer` + `Handler.postDelayed` in `NvAndroidViewSurface` and `NvSurfaceController`.
  - `flutter`: updated `NvCanvasController` to call `session.tickEx`, pacing `NEXT_FRAME` via `SchedulerBinding.scheduleFrameCallback`, `AFTER_MS` via cancellable one-shot `Timer`, and cancelling on `IDLE`/dispose.

---

## 7. Rank 5 Specification: Multi-Pointer `PointerTable`, Core-Routed Raw Pointers & Gesture Arena

Rank 5 lands in three slices (`P5a` → `P5b` → `P5c`). Every host ends up sending *untargeted* OS pointer samples to one core resolver instead of hit-testing, tracking hover/press, synthesizing `Press` and guessing slop itself; pseudo-states (`:hover`, `:active`), capture, `Press`, and later gesture arbitration are decided once, in core, with `CountingAlloc == 0`.

**Audit baseline (`a62df5c10`)**: only `nativeview-backend-skia` calls `pointer_*_in_store`, so `TypedStyle` `:hover` / `:active` never apply on GTK, Qt, Win32, Apple, SwiftUI, Android, Compose or Flutter (each re-implements a reduced tracker: Win32 `hovered_`/`pressed_`, Qt's per-move allocating hover vector, Flutter `_gestures`, SwiftUI `pressBegan`). `InteractionTracker` owns one capture slot that any pointer's up/cancel clears and one `active_chain` a second finger replaces; skia-desktop hard-codes `PRIMARY_POINTER_ID = 1` / mouse and ignores winit `Touch`; Web keeps one `Option<ActivePointerCapture>`; Flutter maps `PointerCancelEvent` to `pointerUp`; slop exists 4× (8 / 4 / 4 / 18 px); `LongPress` has an ABI, six host codecs and `on_long_press` but no producer; `GestureArbitrator` (cross-surface) has no host consumer and allocates `Vec<SurfaceId>` per cancel / winner change.

### 7.1 Decisions

- **`PointerTable`** (`packages/core/engine/src/tracker/pointers.rs`): `[PointerSlot; MAX_ACTIVE_POINTERS = 10]` keyed by `PointerKey { kind: PointerType, id: u32 }` (`(type, id)`: Android ids `0..`, UITouch hashes and the mouse never collide across kinds). Linear scan (≤ 10 compares beats hashing). Overflow **refuses** the 11th contact (`NV_POINTER_OUTCOME_REFUSED` + a `PointerCancel` to its hit target, later samples of that key are dropped until it ends) and never spills to the heap. No `const N` generic (would spread into `LaidOutScene`).
- **W3C capture**: per-slot *pending* + *current* capture target. `set_pointer_capture(key, node)` (active pointer, connected, enabled node, else `CaptureError`) and `release_pointer_capture(key)` write the pending override; it is processed before the next event of that pointer, emitting `LostPointerCapture` to the old and `GotPointerCapture` to the new target. `has_pointer_capture(key, node)` reads the pending target. Implicit capture: `capture_on_primary_down()` owners capture any pointer's primary-button down (each finger captures its own slider); touch and pen contacts implicitly capture their down target. Up / cancel release **only that pointer's** capture (`LostPointerCapture`). Disconnect / disable prunes every slot.
- **Pseudo-states**: `:hover` is driven by the primary *hover-capable* pointer (mouse, hovering pen); touch never sets sticky hover (`@media (hover: none)`), it gets per-pointer `PointerEnter` (top-down at down) / `PointerLeave` (bottom-up at up / cancel) recomputed from its down chain, nothing stored per pointer. `:active` and `Press` synthesis come from the primary pointer only; secondary pointers never replace `active_chain`. `state()` stays O(chains): slots never feed the cascade.
- **Core-routed raw pointers**: hosts push `PointerDown/Move/Up/Cancel/Leave` with `node = NULL` and `EventFlags::RAW_POINTER` (bit 21) through the existing `dispatch_events_ex` (no new slot). `payload[3]` bit 24 is `isPrimary` (core computes it for raw samples; validated: type `<= TOUCH`, bits 25..31 zero). `EventFlags::POINTER_EXT` (bit 22) carries an optional `NvPointerExt { pressure, tangential_pressure, tilt_x, tilt_y, twist, width, height, coalesced_count }` record (+ `NvPointerSample[coalesced_count]`) in `bytes`, validated exactly (length, finiteness, no clash with key/custom framing) and copied onto resolved events. Already-targeted events still work (Web DOM delegation).
- **`SurfaceRuntime` stage 0 "pointer resolution"** (`nativeview_layout::scene::pointer`, shared by `SurfaceRuntime` and skia-desktop through `PointerHitTest`): primary-button primary down → top-layer press ([INV:top-layer-policy-conformance], absorbs the BACKLOG "runtime answers the top-layer press" proposal) → hit test or capture → `PointerTable` + tracker → synthesized `PointerEnter/Leave`, `Got/LostPointerCapture`, `Press` → (P5b) arena. The C ABI disposition word reports `NV_POINTER_OUTCOME_{TARGETED, CAPTURED, CLAIMED, MODAL_BARRIER, REFUSED}` in bits 8.. (`NV_INPUT_DISPOSITION_MASK` keeps the enum) so native hosts can `requestDisallowInterceptTouchEvent` / consume / stop at a modal. One capture-owner walk (`capture_owner`, also `pointer_norm_owner`) replaces skia-desktop `find_capture_target` and Web's chain walk.
- **Gesture settings**: `nv_policy!` `GESTURE_POLICY` defaults (touch slop 8 dp, mouse drag slop 4 px, long press 500 ms, double tap 300 ms, min fling 50 dp/s, max pointers 10) + host-supplied live OS values in `#[derive(NvAbi)] NvGestureSettings` (`0` = policy default) through `NvRuntimeApi::set_gesture_settings`, set once and on change (Android's long-press timeout is an accessibility setting). Every hand-copied slop is deleted.
- **`GestureArbitrator` / `InteropRuntime::arbitrate_pointer` are deleted** (no host consumer, `[INV:extension-point-has-consumers]`, `Vec` allocs); studio-workspace islands keep the orchestrator + channel bus and drop the simulated cross-surface arbitration. A framework surface becomes an arena member in P5b if island embedding needs it.
- **Arena (P5b)**: Flutter rules (first accept wins; eager accept while open wins at close; sole member wins; sweep on up picks the innermost) over a closed `enum CoreRecognizer { Tap, CapturePan, ScrollDrag, ContextMenu }` (no `Box<dyn>` until a module brings 2 consumers). A capture node is an eager win (`touch-action: none`); `touch_action` bits join the `Interaction` table. Nested scroll asks `scroll_chain_can_consume` **once** (no mid-gesture re-arbitration), then drives `apply_scroll_chain` with `SmoothPixels { Started → Moved → Ended }` + release velocity, so fling / paging / chaining come from `ScrollPhysicsEngine`. A winning non-tap member sends W3C `PointerCancel` to the pressed targets and clears `:active`. Timers use one `FrameTickHook` returning `AfterMs(min deadline)` (0% idle CPU).
- **`LongPress` → `ContextMenu`** (kind 1, `on_long_press` → `on_context_menu`): one request for right-click, touch long-press and Menu / Shift+F10; consumers in P5c are desktop-menu `show_context_menu` and the `DropdownMenu` fallback.

### 7.2 Slices

- **P5a (core, ABI, Skia / Web / Flutter)**: split `tracker.rs` into `tracker/{mod, chains, focus, pointers}.rs`; `PointerTable` + W3C capture; delete the allocating `.to_vec()` tracker / scene wrappers (headless moves to the slice APIs); ABI kinds `GotPointerCapture = 13` / `LostPointerCapture = 14`, `isPrimary`, `RAW_POINTER`, `POINTER_EXT` + `NvPointerExt`, `push_pointer_raw(_ext)` in Rust and every host language, `ContextMenu` rename, `NvGestureSettings` + `GESTURE_POLICY`; the resolution stage + app capture API (`EventCx::{set, release, has}_pointer_capture`, drained by the runtime after each dispatch; `cdylib` apps carry them over the optional `NV_IFACE_POINTER` `NvPointerApi`); `GestureArbitrator` deletion; skia-desktop on the core path with winit `Touch`; Web per-`pointerId` capture slots, `isPrimary`, `POINTER_EXT`, no per-down `Vec`s; Flutter `PointerCancel` fix + id / kind / pressure; `CountingAlloc` and a resolution latency bench.
- **P5b (arena + scene hosts, landed)**: `ext/gesture` arena + scroll handoff; Flutter canvas, SwiftUI canvas, Win32 and Qt Quick send raw samples and delete their slop / press / hover code (Flutter joins Flutter's arena through one eager `OneSequenceGestureRecognizer`; SwiftUI uses `SpatialEventGesture` with a UIKit / AppKit fallback; Win32 `WM_POINTER*`). As built:
  - The arena runs inside the pointer stage (`nativeview_layout::scene::pointer::gesture`), so `SurfaceRuntime` and skia-desktop share it. A takeover adds `NV_POINTER_OUTCOME_CONSUMED`; a CapturePan owner is the sole member (it never loses its pointer, and W3C click rules still apply to it). A scroll drag locks to the dominant axis unless its innermost scroller pans both axes.
  - Deadlines are not a registry `FrameTickHook`: a hook only gets a `Transaction`, but a long press must reach the scene (takeover) and dispatch to the app. The scene reports `gesture_demand` (`NextFrame` to arm on the frame clock, since host event timestamps use another clock; `AfterMs(min deadline)`; `Idle`) and `tick_gestures` fires them, next to scroll-physics stepping in `tick_ex` / skia-desktop.
  - No double-tap timer: holding the arena for a second tap would delay every `Press` by `double_tap_ms` and nothing consumes double taps. The W3C click count (`detail`) for text-input multi-click lands with its consumer (P5c).
  - Release velocity reaches the physics engine through `ScrollGestureEnd` (`on_gesture_end`); below the host's `min_fling_dp_s` it is zero.
  - Conformance stays Rust-only, as §7.3 says: no host ports the arena, so exported vectors would have no consumer. `gesture_arena` is the conformance table.
- **P5c (native-widget hosts + consumers, landed)**:
  - **P5b leftovers & validation parity**: `ChartCanvasView.java` migrated to Android `GestureDetector`; dead Dart `OverlaySlab.pressOutcome` / `NvSceneTree.topLayerPress` and Dart press vectors deleted; TS (`host-ts`) and Swift (`host-swift`) `NvPointerExt` / `TARGET_LOCAL_NORM` ingress validation parity with Rust; OS event timestamps (`QInputEvent::timestamp`, `GetMessageTime`/`POINTER_INFO::dwTime`, `NSEvent`/`UITouch`/`DragGesture.Value.time`, Flutter `event.timeStamp`) and OS gesture settings (`QStyleHints`, `NSEvent.doubleClickInterval`, `GtkSettings`, Android `ViewConfiguration`); arena polish (dead `eager`/sweep-on-up removed, event-clock tick timestamps, multi-finger touch scroll handoff, `scroll_chain_can_consume` overflow guard, `InteractionEvent::Wheel` unified in `SurfaceRuntime`).
  - **W3C click count (`detail`) & `ContextMenu` synthesis**: zero-alloc `ClickTracker` on `InteractionTracker` (`NvGestureSettings.double_tap_ms` + slop) driving `Press.click_count()` (`payload[2]`) and `TextInputSkiaSystem` double/triple-click (deleting hand-rolled `Instant::now()` multi-click); Web `MouseEvent.detail()` forwarding; right-click (`button == 2`, modal-barrier aware) and unconsumed `ContextMenu` / `Shift+F10` keyboard synthesis in core (`SurfaceRuntime` + `DesktopSession`); lazy Web `"contextmenu"` delegation.
  - **Framework consumers (`nativeview-ui`)**: zero-cost `PanNodeExt::on_pan` over `VelocityTracker::DRAG` migrating `Slider`, `RangeSlider`, `SplitPane`, and `BottomSheet`; platform-native-first `ContextMenu` consuming `on_context_menu` via `desktop-menu` `show_context_menu` with shared anchored top-layer `build_menu_panel` fallback.
  - **Native-widget hosts**: AppKit, UIKit, GTK4, Qt 6 Widgets, Android Views, and Jetpack Compose forward raw pointer samples (`RAW_POINTER` + OS timestamps + pressure) with outcome-driven `MODAL_BARRIER | CLAIMED | CONSUMED` interception (`requestDisallowInterceptTouchEvent` / `change.consume()` / gesture claim / swallow) and duplicate-`Press` suppression while preserving accessibility `performClick` / keyboard activation.

### 7.3 Verification

- No cross-language conformance vectors: unlike the top-layer press, no host ports the resolver (every native host sends raw samples to the one Rust resolver; Web delegates hit testing and capture to the browser), so the Rust suites are the conformance: `nativeview-layout` `pointer_resolve` (capture, implicit touch capture, overflow, modal barrier, secondary buttons, `:hover` / `:active` primary-only) and `nv_runtime` `raw_pointer_dispatch` (C-ABI path, app capture requests, gesture settings).
- `CountingAlloc == 0` for 10-pointer down / move / up / cancel, overflow, and capture transitions through the resolver and `SurfaceRuntime::dispatch_events_ex`; a raw-pointer resolution latency bench.
- `codegen abi --check`, arch-invariants (incl. `[INV:host-policy-single-source]`), wasm32 core check, Web / Flutter / skia-desktop suites.

---

## Rank 4 — Unified `MemoryPressureHub`, `AssetSource`, `ResourceDecoder`, & Generalized Async Resource Pipeline (`packages/core/resources`)

### Slice P4a — Unified `MemoryPressureHub` & `notify_memory_pressure` C ABI

- **Core `MemoryPressureHub` & `MemoryTrimParticipant` (`packages/core/resources/src/memory_pressure.rs`)**:
  - `wasm32`-clean `pub trait MemoryTrimParticipant: Send + Sync` (`name()`, `trim_memory(level) -> MemoryTrimOutcome`), `MemoryTrimRegistration` RAII guard, and `MemoryPressureHub` (`new()`, `global()`, strong/scoped/weak registration, zero-alloc `notify()` over a copy-on-write participant snapshot (since P4b), never holding a lock while invoking `trim_memory` or dropping `Arc`s).
  - Single-source `NvMemoryTrimReport` + `NvRuntimeApi::notify_memory_pressure` C ABI across C/C++/Swift/Java/Dart/TS, wired into `SurfaceRuntime`, `ImageCache::shared()`, `SvgSkiaSystem`, and every native host (`skia-desktop`, `apple`, `swiftui`, `android`, `compose`, `flutter`, `gtk`, `qt`, `windows`) while preserving `!Send` GPU presenter drop order (`[INV:gpu-context-loss-drop-order]`).

### Slice P4b — `AssetSource`, `ResourceDecoder<T, P>`, & Generalized `AsyncResourceState` / `ResourceWorkerPool`

- **Core Extension Points (`packages/core/resources/src/{asset/,decoder.rs,chain.rs}`)**:
  - `AssetSource` (`AssetPayload` with shared-or-owned `AssetBytes` + optional media type, typed `AssetError` incl. `InvalidEncoding` / `NotRegularFile`, `DEFAULT_MAX_ASSET_BYTES`), strict `percent_decode_path` / `decode_relative_asset_path`, `read_bounded_file` (regular files only; Unix opens with `O_NONBLOCK` and checks the opened file, so a FIFO never blocks), `read_contained_file` (canonicalize + `starts_with` symlink containment, then `O_NOFOLLOW`), built-in `FileAssetSource` (`file://` authority empty or `localhost`; Windows accepts only drive-absolute paths, never UNC).
  - `ResourceDecoder<T, P = ()>` (`DecodedResource<T>`, `ResourceDecodeError`).
  - `AssetSourceChain` / `DecoderChain<T, P>` share one copy-on-write `ArcChain` (`RwLock<Arc<[Arc<D>]>>`): dispatch clones one `Arc` snapshot (`CountingAlloc == 0`), holds no lock while calling entries, and tolerates re-entrant / concurrent registration; `register` = highest priority, `push` = lowest, both replace by name. Process-wide registries: `AssetSourceChain::global()` and per-`(T, P)` `DecoderChain::global()`; `MemoryPressureHub::notify` uses the same snapshot list.
- **Generalized Async Resource Pipeline (`packages/core/resources/src/pipeline/`)**:
  - Concrete `ResourceClock` (`Manual(Arc<AtomicU64>)` + native `Monotonic(Instant)`), `CoalescedWake`, `wasm32`-clean `AsyncResourceState<K, V, S = FastBuildHasher>` (resident `SlabLru`, `ResourceGeneration` fence, bounded failure backoff and in-flight ledger driven by the caller's `now_ms`, `purge`; also the state of the `nv_image_cache_*` host C ABI), and native bounded `ResourceWorkerPool<K, J, S>` (LIFO newest `frame_epoch`, `DroppedAsOldest` overflow reported as not accepted, generation-fenced dedup, scheduled wakes, `hold`/`drain`, `catch_unwind` handlers, no self-join, spawn-failure recovery, and race-free shutdown).
- **Production Consumers (`>= 3` Crates Each) & Zero Legacy Shims**:
  - `ResourceDecoder`: `nativeview-image` (`image_decoders()` = global image chain seeded with `PngResourceDecoder`, consulted by every `ImageCache` after its per-cache chain), `nativeview-image-skia` (`SkiaImageResourceDecoder` pushed behind PNG for JPEG/WebP/GIF/...), and `nativeview-svg` (`svg_decoders()` seeded with `SvgFlatResourceDecoder` + feature-gated `SvgMarkupResourceDecoder`; `SvgPicture::decode` and the `svg_picture!` compile-time bake decode through it).
  - `AssetSource`: `nativeview-image` (`DataUriAssetSource` with a size cap, `RegisteredBytesAssetSource`, `ImageCache` resolving its own chain then `AssetSourceChain::global()`; cache state on `AsyncResourceState`, decodes on `ResourceWorkerPool`, lock-free `ImageSlotHandle` `CountingAlloc == 0`), `nativeview-filesystem` (`StandardPathAssetSource<B>` for `nv-path://data|cache|temp/<rel>`, each rooted at the app's own subdirectory of the OS directory, user/config directories opt-in, registered by `hosts/skia-shell` via `register_standard_path_assets`), and `nativeview-assets` (`BundleAssetSource` for `asset://`: Apple NSBundle core, `<exe dir>/assets` on Linux/Windows, registered by `hosts/skia-shell` via `register_bundle_assets`; the Apple, web and Android image leaves share its relative-path rules through one fixture).

---

## 8. Rank 6 Specification: Under-Wired `SlotRegistry` Seams & Multi-Extension `TypedStyle`

Rank 6 completes the Tier-2 sparse-table `SlotRegistry` wiring across layout, hit-testing, drag payloads, and multi-extension styles with `CountingAlloc == 0`.

### Slice P6a — `LeafMeasureHook`, `DragPayloadContributor`, & `LeafHitTestHook`

- **`SlotRegistry::unregister`** (`packages/core/engine/src/ext/slot_registry.rs`): symmetric deregistration clearing both slot and `u128` mask bit.
- **`LeafMeasureHook` everywhere**: shared `replaced_intrinsic_size` helper (`packages/core/layout/src/leaf_measure.rs`), forwarding through `LaidOutScene`, `RuntimeBuilder`, `SurfaceRuntime`, and `SkiaBackend`, and full `StoreLayoutEngine::register_measure_hook` support in `YogaLayoutEngine` (`packages/modules/layout-yoga`). Production module hooks: `ImageMeasureHook` (`nativeview-image`, `feature = "layout"`) and `SvgMeasureHook` (`nativeview-svg`, `feature = "layout"`), registered in `hosts/skia-shell`.
- **`DragPayloadContributor` hosted on `LaidOutScene`**: `DragPayloadRegistry` hosted directly on `LaidOutScene` with `register_drag_contributor` / `unregister_drag_contributor` / `resolve_drag_payload` forwarded through `RuntimeBuilder`, `SurfaceRuntime`, and `SkiaBackend`, and wired into `skia-desktop` (`build_internal_payload`). Built-in `TextDragContributor` (`packages/core/layout/src/drag.rs`), `ImageDragContributor` (`packages/modules/image`), and `LinkDragContributor` (`hosts/skia-shell`).
- **`LeafHitTestHook` replacing ad-hoc `has_plugin_fg` closure**: `LeafHitTestHook` (`LeafHitTestContext`, `LeafHitOutcome`, `ForegroundLeafHitHook`) hosted in a 32 B inline `SlotRegistry` on `LaidOutScene`; deleted `hit_test_with_plan_and_fg` and ad-hoc closures from `packages/core/layout/src/scene/hit/`. Consumers: `SkiaTableHitHook` (auto-synced with `SkiaTableRegistry::foreground_mask()`) and `SvgHitTestHook`.

### Slice P6b — Multi-Extension `TypedStyle::extension` (`Empty | One | Many`)

- **`StyleExtensions`** (`packages/core/style/src/ext.rs`): inline `enum StyleExtensions { Empty, One(StyleExtensionBox), Many(Arc<Vec<StyleExtensionBox>>) }` (`<= 24 B` compile-time asserted, 0-alloc `Clone` via `Arc::clone`, order-independent `PartialEq` by concrete `TypeId`, automatic collapse from `Many` back to `One`/`Empty`).
- **API & Merge/Apply/Clear Semantics**: `TypedStyle::extension_mut<T>` coexists with distinct concrete extension types without overwriting; added `TypedStyle::extension_count()` and `TypedStyle::remove_extension<T>()`; `merge_extension` keeps a 0-`Vec` fast path for 0/1 same-type extensions and merges multi-extension sets per `TypeId`; `apply_to_tx` matches `prev` per `TypeId` with O(1) `Arc::ptr_eq` skip (`CountingAlloc == 0`); `clear_diff_from` invokes `clear_from` for each extension present in `self` and absent from `next`.

---

## 9. Rank 7 Specification: `FontSource`, `TextMeasurer` Baseline/Caret Metrics, & Skia-Free `nativeview-compositor`

Rank 7 unlocks pluggable custom/bundled font loading, baseline/caret/hit-test text geometry, and a renderer-agnostic 2D compositor (`packages/core/compositor`) that compiles cleanly for `wasm32-unknown-unknown` with zero `skia-safe` dependency.

### Slice P7a — `FontSource` Seam & `TextMeasurer` Baseline/Caret/Hit-Test Extension

- **Core `FontSource` (`packages/core/resources/src/font.rs`)**: `wasm32`-clean `FontFormat` (`TrueType | OpenType | Woff | Woff2 | Collection | Unknown` + `sniff`), `FontQuery`, `FontFaceData`, `pub trait FontSource: Send + Sync`, `FontSourceChain` (copy-on-write snapshot dispatch over `ArcChain`, `load_uri` falling back to `AssetSourceChain`), and lock-free `MemoryFontSource` (`CountingAlloc == 0` on steady-state lookups).
- **Production Consumers (`[INV:extension-point-has-consumers]`)**:
  - `BundleFontSource` (`packages/modules/assets/src/font.rs`): resolves `asset://fonts/<slug>{,-bold,-italic,-bold-italic}.{ttf,otf,ttc}` and direct `asset://` URIs via `BundleAssetSource`, plus `register_bundle_fonts()`.
  - `CosmicFontSource` & dynamic loading (`packages/backends/skia/src/text/font_source.rs`): atomic `has_system_fonts`/`loaded_font_count`, `load_font_bytes`, `load_font_face`, `load_from_font_source`, `load_font_uri`, and `CosmicFontSource: FontSource`.
- **`TextMeasurer` Metrics & Caret (`packages/core/layout/src/{measure,text_metrics}.rs`)**: `Copy` structs `TextMetrics` (`width`, `height`, `first_baseline`, `last_baseline`, `line_count`), `CaretRect`, and `TextHitPosition`, default zero-alloc heuristic implementations on `TextMeasurer` (forwarded by `Arc<T>`), and exact HarfBuzz implementations on `CosmicTextEngine`.

### Slice P7b — Skia-Free `packages/core/compositor` (`nativeview-compositor`)

- **Core Crate (`packages/core/compositor`)**: owns `CompositorScene`, flat `Copy` `PropertyTrees`, `ChunkArenas`, `SceneParagraph`, `DisplayList`/`PaintOp`, `PluginPaintPhase`, static-dispatch `CompositorFrameHooks: StackingOverrides` (ZST `NoFrameHooks`) & `CompositorPlugins` (ZST `NoPlugins`), `SceneSyncEnv<'a, L, H, P>` over `LaidOutScene<L>`, and generic `pub trait ReplaySink` + `pub fn replay_scene_into<S: ReplaySink>` (`wasm32`-clean, zero `skia-safe` or backend deps, `CountingAlloc == 0` on warm scroll + replay, Criterion `benches/replay.rs`).
- **Consumers**:
  - `packages/backends/skia`: consumes and re-exports `nativeview-compositor`, implementing `CompositorFrameHooks` for `SkiaFrameHooks`, `CompositorPlugins` for `SkiaTableRegistry`, and `ReplaySink` for `SkiaReplaySink` (retaining 100% pixel-oracle and `compositor_zero_alloc` parity while slashing `packages/backends/skia` production LOC and lowering its `BACKEND_PROD_LOC` ratchet).
  - Skia-free `DisplayListSink` (`materialize_scene_display_list`) and `CountingReplaySink` (`tests/skia_free_sink.rs`) verify full `CompositorScene` sync and zero-alloc replay without linking Skia.
