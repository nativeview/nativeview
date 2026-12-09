# Declarative press haptics (`haptic(...)` on pressables)

**Approved design doc (in implementation).** Records the approved architecture and all user decisions (§11). It covers option B (declare the haptic on the node) plus option C1 (automatic toggle haptics on `Switch` via the hidden switch overlay on iOS web; C2 visible native switch is rejected). The call-based `HapticsSpec` stays and gains `interaction` (`ToggleOn` / `ToggleOff` / `LongPress`) and `prepare`. Option A (scripted `label.click()` for iOS 17.4–26.4) is rejected (§7).

## 0. TL;DR

- **Problem.** iOS Safari has no `navigator.vibrate`. Its only haptic is the tick of `<input type="checkbox" switch>` (Safari 17.4+). Since iOS 26.5 ([WebKit bug 309082](https://bugs.webkit.org/show_bug.cgi?id=309082)), a scripted click on a label reaches the switch as untrusted, and untrusted clicks play no tick. Only the user's own tap on a label wired to the switch still ticks. So on current iOS a haptic must be attached to the tap target *before* the tap. Our call-based `HapticsSpec::impact()` comes too late: it runs after the click has been dispatched to Rust.
- **Design.**
  - Pressables declare `haptic(PressHaptic::Selection)`, opt-in press-in `haptic_on(PressPhase::Down, ...)`, or trigger-specific `haptic_for(HapticTrigger::..., ...)`. The haptics module stores all four trigger slots (`press`, `press_down`, `long_press`, `snap`) packed into a single 4-byte `u32` word in its sparse table `nv.haptic` (0 bytes for non-haptic nodes).
  - **Every native platform and Android/Chromium web:** a pre-dispatch `InputInterceptor` (X1) owned by `nativeview-haptics` observes `PointerDown`, `Press`, and `ContextMenu`, calls `HapticsSpec::prepare` on `PointerDown` (or fires immediately when `PressPhase::Down` is set), fires the activation style on `Press` (all pointer/input types: touch, pen, mouse, keyboard, AT), and fires `LongPress` on `ContextMenu`.
  - **iOS web:** `HapticWebSystem` lazily attaches a transparent `<label>` with a hidden `<input type="checkbox" switch>` as a plugin decoration child **only** on eligible nodes declaring an activation haptic (`PressPhase::Activate`) and **only** on iOS-switch-capable engines, recycling detached overlays through a bounded DOM pool with a single shared JS listener (0 per-node Wasm closures).
  - **Windows:** `packages/modules/haptics/windows/` implements `Windows.Devices.Haptics.SimpleHapticsController` (haptic pens and touchpads: `Click`, `Press`, `Release`, `Success`, `Error` waveforms) via the WinRT COM ABI, returning `Unsupported` honestly when no controller is present.
- **New backend machinery: one.** A generic "plugin decoration child" capability (`WebTableCaps::DECORATION` + `WebSystemCommitCtx::{set_decoration, clear_decoration}`) on `WebTableSystem`, with ≥ 2 consumers (`HapticWebSystem` and `ToggleWebSystem` / toggle overlay), justified in `BACKEND_SUBMODULES`. No new scene fact, no new `NvRuntimeApi` surface.

## 1. Platform facts

| Platform | Haptic source | Constraint |
|---|---|---|
| iOS Safari 17.4–26.4 | switch toggle, including a scripted `label.click()` during a user gesture | one fixed tick, no intensity or pattern |
| iOS Safari ≥ 26.5 | switch toggle from a **trusted** tap only ([WebKit 309082](https://bugs.webkit.org/show_bug.cgi?id=309082), commit `fc1ef83`, May 2026) | the haptic must be wired before the tap; no deferred or async haptic; patterns impossible (`setTimeout` clicks are untrusted) |
| iPadOS, macOS Safari | the switch exists, no Taptic Engine | nothing plays; harmless |
| Android Chrome, Chromium | `navigator.vibrate(pattern)` | needs sticky user activation; on/off only, no intensity |
| Firefox, desktop browsers | none | `Unsupported` |
| Future | [Web Haptics API](https://github.com/WICG/web-haptics) ([explainer](https://github.com/MicrosoftEdge/MSEdgeExplainers/blob/main/Haptics/explainer.md)): `navigator.playHaptics(effect, intensity)` plus a declarative CSS form (§4.2) | effects `hint` / `edge` / `tick` / `align`, intensity 0–1; no capability query; not shipped anywhere; Blink intent to prototype, [WebKit position open](https://github.com/WebKit/standards-positions/issues/747) |

The declarative CSS form has the same shape as this proposal: a per-element effect fired by an interaction, gated to the last input device. §4.2 maps `nv.haptic` onto it once a browser ships it.

Pulsar's web SDK ([docs](https://docs.swmansion.com/pulsar/sdk/web/)) shows the other ceiling. It simulates intensity on `vibrate` with on/off timing and falls back to audio on iOS; it has no real iOS web haptics. Its PWM intensity simulation is a possible later refinement of the Android web patterns (open question 6).

## 2. API

```rust
view! {
    Node(on_press: move |_| save(), haptic: PressHaptic::Impact(ImpactStyle::Light)) { "Save" }
    Node(on_press: move |_| select(i), haptic: PressHaptic::Selection) { … }
    Node(on_press: move |_| drum(), haptic_on: (PressPhase::Down, PressHaptic::Impact(ImpactStyle::Rigid))) { "Pad" }
    Node(on_context_menu: move |_| menu(), haptic: PressHaptic::LongPress) { "Hold" }
}
```

- **Styles.** `PressHaptic = Selection | Impact(ImpactStyle) | Notification(NotificationHaptic) | ToggleOn | ToggleOff | LongPress`, backed by `HapticsSpec`'s `impact`, `notification`, `selection`, `interaction(InteractionHaptic::{ToggleOn, ToggleOff, LongPress})`, and `prepare(HapticStyle)` host ops so every platform keeps one single-sourced mapping per style (§4).
- **Trigger model & phases.** `nv.haptic` stores four independent trigger slots packed into one `u32` word (`HapticTrigger::{PressActivate, PressDown, LongPress, Snap}`), matching the CSS event-trigger model so scroll-snap haptics can land later without a schema change:
  - **Default activation phase (`PressPhase::Activate` → `InteractionEvent::Press`):** `haptic(style)` writes the activation slot (except `PressHaptic::LongPress`, which routes automatically to the `long_press` slot so it fires on long-press recognition, never on `Press`). Activation fires on all platforms including iOS web, matches Apple's guidance, and never ticks on a touch that turns into a scroll.
  - **Opt-in press-in phase (`PressPhase::Down` → `InteractionEvent::PointerDown`):** `haptic_on(PressPhase::Down, style)` writes the `press_down` slot for tactile press-in feedback (drum pads, tactile keys, drag handles) on native platforms and Android/Chromium web. **iOS web degradation:** Safari's `<input type="checkbox" switch>` only ticks on trusted `click` (pointer-up activation), never on `pointerdown`. A `PressPhase::Down`-only declaration therefore degrades to **none** (silent, no overlay) on iOS web rather than firing at the wrong moment on release. Authors wanting cross-platform feedback use the default `PressPhase::Activate`, or attach both phases.
  - **Long press (`HapticTrigger::LongPress` → `InteractionEvent::ContextMenu`):** `haptic(PressHaptic::LongPress)` (or `haptic_for(HapticTrigger::LongPress, style)`) fires on long-press recognition (`ContextMenu`), never on `Press`. On iOS web it is silent because a long press on a label produces no `click`.
  - **Scroll-snap (`HapticTrigger::Snap`):** reserved in the 4-byte `nv.haptic` row layout now (`haptic_for(HapticTrigger::Snap, style)`). Firing on snap events stays in `BACKLOG.md` until core scroll-snap machinery lands.
- **All input modalities fire (no pointer-type gating).** Touch, pen, mouse, keyboard, and assistive-technology activations all fire a declared haptic wherever the platform can play one. On macOS, Force Touch trackpads play through `NSHapticFeedbackManager.defaultPerformer` on mouse/trackpad clicks as well. **iOS web caveat:** keyboard and VoiceOver activation target the owner element without a trusted tap on the hidden `<label>`, so iOS web only ticks on pointer taps (documented in §4).
- **Prepare on pointer-down (`HapticsSpec::prepare`).** On `PointerDown` over a non-disabled node declaring an activation or long-press haptic (when no `PressPhase::Down` haptic fires immediately), the interceptor calls `HapticsSpec::prepare(style)` (swallowing `Unsupported`). On iOS this wakes the cached singleton `UIFeedbackGenerator` for that style before finger-up, cutting first-tap cold-start latency. Generators are always cached process-wide (one per style, never per node).
- **Disabled.** A disabled subtree (`is_subtree_disabled`) never fires in the interceptor (neither `PointerDown`, `Press`, nor `ContextMenu`). On iOS web the overlay's `<input>` mirrors `disabled`, so a tap on a disabled control plays no tick either.
- **Drag, scroll, pointer cancel.** When `ScrollDrag` / `CapturePan` wins the gesture arena, `Tap` never emits `Press`, so no activation haptic fires. iOS web agrees: a touch that turns into a scroll produces no `click`.
- **Modifier spelling.** `NodeHapticExt` (in `nativeview-haptics`, feature `view`, since core never depends on modules) adds `.haptic(style)`, `.haptic_on(phase, style)`, and `.haptic_for(trigger, style)` on `Node` and `LeafNode`, plus `haptic_modifier(...)` for `ModifierList` (used by `nativeview-ui::Switch`). `view!` named arguments lower directly to builder method calls, resolving `NodeHapticExt` whenever the trait is in scope.

## 3. Data and placement

| Piece | Where | Why ([backend-slimming](./archive/backend-slimming.md) §3.2 / §4) |
|---|---|---|
| `#[derive(NvTable)] #[nv_table(name = "nv.haptic", storage = "sparse", flags = "publish", priority = 50)] struct Haptic { #[effect(paint)] packed: u32 }` | `packages/modules/haptics/src/table.rs` | Module-owned like `nv.link` and `nv.toggle`; sparse, so 0 bytes for nodes without it. All 4 triggers (`press`, `press_down`, `long_press`, `snap`) pack as 4 `u8` style codes (`0 = unset`, `1..=12 = HapticStyle`) into one 32-bit word (4 bytes per haptic node). |
| `HapticPressInterceptor` (X1 `InputInterceptor`) with mask `PRESS \| POINTER_DOWN \| CONTEXT_MENU`; always `PassThrough` | `packages/modules/haptics/src/press.rs`, installed via `install_haptics_runtime` (`SurfaceRuntime`) and automatically once per `ReactiveSurface` when `NodeHapticExt` mounts | X1 already exists with ≥ 2 consumers (`ShortcutsRuntimeInterceptor`, `TvRuntimeInput`, skia-desktop key routing, web keys). Runs pre-dispatch, so the haptic fires even if the app handler panics or blocks. Steady state: 1 sparse-row probe + 1 host-op call, 0 allocations (guarded with `CountingAlloc`). |
| Host call | `Arc<dyn HapticsBackend>` (single binary / runtime) or cached `DirectHapticsClient` (Direct-FFI `cdylib` app & `ReactiveSurface`) | Reuses `HapticsSpec` host ops (`impact`, `notification`, `selection`, `interaction`, `prepare`). Every platform's style mapping stays single-sourced in its haptics host (§4). |
| Single-sourced Android web PWM patterns | `packages/modules/haptics/src/policy.rs` (`nv_policy!`) → generated `web/js/nv_haptics_policy.generated.js` | Eliminates hand-copied vibration timing tables in `host.js` ([INV:host-policy-single-source]). |
| iOS web overlay | `HapticWebSystem: WebTableSystem` in `packages/modules/haptics/web` | Module web leaf behind `WebTableSystem`. Uses `web_sys` DOM rendering only; browser vibration calls still go strictly through `export_haptics_web_host!` + `web/js/host.js` ([INV:web-host-generated-bindings]). |
| Plugin decoration child | `WebTableCaps::DECORATION` + `WebSystemCommitCtx::{set_decoration, clear_decoration}` in `packages/backends/web/src/table/` | **The only backend change.** A plugin-owned trailing child marked `data-nv-decoration` without `data-nv-id`, skipped by live child reconciliation and hydration pairing. `table/` is already `ExtensionInfra` in `BACKEND_SUBMODULES`; backed by ≥ 2 consumers (`HapticWebSystem` + `ToggleWebSystem` / toggle decoration). |

**Why no scene fact and no `NvRuntimeApi` addition.** Native hosts never need to know which node has a haptic. The runtime / `ReactiveSurface` owns the store, runs the pre-dispatch X1 interceptor, and invokes the `HapticsSpec` Direct-FFI ops the host already registered. Every haptics host executes non-blockingly and caches its platform generators process-wide.

## 4. Per platform

| Platform | OS API per style | Degrades | New work |
|---|---|---|---|
| **iOS (SwiftUI / UIKit hosts, skia iOS)** | `UIImpactFeedbackGenerator(.light/.medium/.heavy/.soft/.rigid)`, `UINotificationFeedbackGenerator(.success/.warning/.error)`, `UISelectionFeedbackGenerator`, plus `ToggleOn → .light`, `ToggleOff → .soft`, `LongPress → .heavy`; singleton process-wide `NvIosHapticCache` (1 generator per style, never per node); `prepare(style)` calls `[gen prepare]` on `PointerDown` | system haptics off → silent (OS) | `interaction` + `prepare` in `core.m`, `Host.swift`, `Core.mm`, `src/native.rs` |
| **macOS (SwiftUI, skia-desktop)** | `NSHapticFeedbackManager.defaultPerformer.perform(..., performanceTime: .now)`: `Selection/Light/Soft/ToggleOff → .alignment`, `Medium/LongPress → .generic`, `Heavy/Rigid/ToggleOn → .levelChange`; notifications fire multi-pulse sequences (`Success → .alignment + .levelChange @ 90ms`, `Warning → .levelChange + .generic @ 120ms`, `Error → 3× .levelChange @ 0/80/160ms`); `prepare → Ok` (no-op). Fires for mouse/trackpad clicks too (Decision 1) | Force Touch trackpad required (active finger contact); external mouse without actuator → silent | `interaction` + `prepare` in `core.m` |
| **watchOS** | `WKInterfaceDevice.current().play(...)`: `Selection/Light/Medium/Soft/LongPress → .click`, `Heavy/Rigid/ToggleOn → .directionUp`, `ToggleOff → .directionDown`, `Success/Warning/Error → .success/.notification/.failure`; `prepare → Ok` | coarse | `interaction` + `prepare` in `core.m` |
| **Android (Compose / Views)** | Prefer `View.performHapticFeedback` on the surface's attached `View` (or Activity `decorView`): `Selection → SEGMENT_TICK` (API 34+) / `CLOCK_TICK`, `Light/Soft → KEYBOARD_TAP`, `Medium → VIRTUAL_KEY`, `Heavy/Rigid/LongPress → LONG_PRESS`, `Success → CONFIRM` (API 30+), `Warning/Error → REJECT` (API 30+), `ToggleOn → TOGGLE_ON` (API 34+) / `VIRTUAL_KEY`, `ToggleOff → TOGGLE_OFF` (API 34+) / `CLOCK_TICK`. Fallback to `Vibrator` (`VibrationEffect.createPredefined` / `createOneShot`) when no `View` is bound or API < 30 for Confirm/Reject. Compose `HapticFeedbackType` helper maps `ToggleOn`/`ToggleOff`/`LongPress`/`Confirm`/`Reject`/`SegmentTick`/`TextHandleMove`/`VirtualKey`/`KeyboardTap`. `prepare` is a no-op when view or vibrator exists, else `Unsupported` | no view & no vibrator → `Unsupported`; respects system "touch feedback" setting on `View` path with no `VIBRATE` permission | `AndroidHapticsHost.kt` + `NvAndroidDirectHosts.kt` + Compose helper + JVM tests |
| **Flutter** | `HapticFeedback`: `Light/Soft/Success/ToggleOn → lightImpact`, `Medium/Warning → mediumImpact`, `Heavy/Rigid/LongPress → heavyImpact`, `Selection/ToggleOff → selectionClick`, `Error → vibrate`; `prepare` checks `ServicesBinding` (no-op) | coarse on notification/toggle kinds | `interaction` + `prepare` in `packages/modules/haptics/dart` & `packages/packs/standard-flutter` |
| **Windows (Win32 / Skia desktop)** | `Windows.Devices.Haptics.SimpleHapticsController` (haptic pen via `PenDevice::FromPointerId` + touchpad/chassis via `VibrationDevice::GetDefaultAsync`) over WinRT COM ABI (`combase.dll`, zero C++/WinRT NuGet dep): caches controller & supported waveforms (`Click` `0x1003`, `Press` `0x1006`, `Release` `0x1007`, `Success` `0x1010`, `Error` `0x1011`, `BuzzContinuous` `0x1004`, `RumbleContinuous` `0x1005`) with per-style intensity scaling when `IsIntensitySupported`. `prepare` probes/warms controller cache | no haptic controller present → honest `Unsupported` | `packages/modules/haptics/windows/` (`core.{h,c}`, `Core.cpp`, `host.hpp`) + `NativeHaptics` Windows support |
| **C++ hosts: GTK / Qt (Linux) & Skia Linux** | `UnsupportedHapticsHost` / `NativeHaptics` → explicit `NV_MOD_UNSUPPORTED` (macOS GTK/Qt shells route to `AppleHapticsHost`) | silent (`Unsupported`, swallowed by press interceptor) | `interaction` + `prepare` return `NV_MOD_UNSUPPORTED` + tests |
| **Web, Android / Chromium** | `navigator.vibrate(frozen PWM pattern)` via `WebHapticsHost` (`web/js/host.js`), patterns single-sourced from `nv_policy!` (`packages/modules/haptics/src/policy.rs`): PWM micro-pulses simulate intensity/sharpness per style (`Selection`, `Impact*`, `Notification*`, `ToggleOn`, `ToggleOff`, `LongPress`); `prepare` validates style and checks API presence without vibrating | desktop Chrome has API without motor; missing/refused API → `Unsupported` | `policy.rs` + generated JS policy + `host.js` + `host.test.mjs` |
| **Web, iOS Safari** | Lazy, pooled `<label><input type="checkbox" switch></label>` decoration child (§4.1) on eligible activation nodes only | one fixed system tick for every activation style; `PressPhase::Down`, `LongPress`, keyboard, and VoiceOver activation cannot tick (silent, documented) | `HapticWebSystem` + `WebTableCaps::DECORATION` |
| **Web, Firefox / other** | `Unsupported` (swallowed by press interceptor); no overlay created | silent | none |

### 4.1 iOS web overlay & element pooling strategy

Rendered lazily by `HapticWebSystem::commit_node` **only** for connected nodes with an activation (`PressPhase::Activate`) `nv.haptic` row when the iOS-switch capability is active:

```html
<button data-nv-id="42" …>Save
  <label data-nv-decoration data-nv-haptic aria-hidden="true" style="position:absolute;inset:0;touch-action:inherit;-webkit-tap-highlight-color:transparent">
    <input type="checkbox" switch tabindex="-1" aria-hidden="true" data-nv-haptic-input style="position:absolute;width:1px;height:1px;margin:0;visibility:hidden">
  </label>
</button>
```

- **Why per-eligible-node + bounded detached pool (not a single roving overlay moved on `pointerdown`).**
  - Moving one roving `<label>` into the tapped node inside `touchstart`/`pointerdown` has two fatal iOS Safari hazards: (1) inserting a covering element during `touchstart` triggers WebKit's first-tap content-mutation heuristic (swallowing the tap or shifting the `mousedown`/`mouseup` common ancestor off the `<label>`, which plays **no tick** on iOS 26.5+ because only a trusted tap directly on the `<label>` ticks); and (2) running a root `touchstart` DOM mutation (`removeChild`/`appendChild` + style recalc) on every touch stalls scroll start.
  - Instead, `HapticWebSystem` attaches overlays **lazily only on mounted, eligible, activation-haptic nodes on iOS-web-capable engines** (0 elements on Android, desktop Chrome, Firefox, desktop Safari; 0 elements on `PressPhase::Down`-only or `LongPress`-only nodes), removes them immediately on detach/unmount/ineligibility, recycles removed `<label><input>` pairs in a **bounded pool (cap 64)** so virtualized lists and remounts reuse existing DOM elements with 0 `createElement` calls, and shares **one single JS `stopPropagation` function** across every `<input>` (0 Wasm `Closure` allocations per node even at 10,000 mounted haptic nodes).
- **Capability, decided once per document in Rust (`web_sys`).** `'switch' in HTMLInputElement.prototype && !('vibrate' in navigator) && navigator.maxTouchPoints > 0` (overridable in tests). Holds on iPhone and iPad Safari; false on desktop Safari, Android Chrome, and Firefox.
- **Event-target mapping.** The label and input carry `data-nv-decoration` and no `data-nv-id`. `for_each_owned_ancestor` resolves them to the owner node, so `Press`, pointer events, and `:active`/`:hover` state rules land on the owner unchanged. The shared JS listener on `<input>` stops `click`, `input`, and `change` propagation at the input (without calling `preventDefault()`, preserving the native switch toggle & tick), so the root click listener sees exactly one `click` (target: the `<label>`) and no form/control sees checkbox changes.
- **Leaf-only rule.** No overlay on a node whose subtree holds interactive descendants (links, inputs, buttons, text inputs, focusable controls, nested pressables): the overlay would cover them. Those nodes skip the overlay on iOS; a debug warning reports them.
- **No native activation behaviour.** No overlay on `a[href]`, `button[type=submit]`, `summary`, `details`, form controls (`input`/`select`/`textarea`), or `draggable` nodes.
- **Accessibility.** Label and input are `aria-hidden="true"`; input has `tabindex="-1"` and `visibility:hidden` (unfocusable). Owner role, accessible name, and Tab order are unchanged.
- **Scroll and touch-action.** `touch-action: inherit` preserves the owner's computed `touch-action` (`none` on drag surfaces, `manipulation`/`auto` elsewhere).
- **Positioning.** `HapticWebSystem` adds `nv-haptic-host` (`position:relative`) only when the store's `Layout.position` is `Static` — decided purely from `NodeStore`, zero DOM read-back ([INV:web-no-dom-readback]).
- **Disabled.** `input.disabled` mirrors `is_subtree_disabled(store, node)` (watching `Interaction`).
- **SSR and hydration.** SSR never emits the overlay. `HapticWebSystem` attaches it after hydration and on live commits. Hydration pairing and live child reconciliation explicitly skip `data-nv-decoration` children.
- **Lifecycle.** Removed and returned to the pool when `nv.haptic` detaches, the node becomes ineligible, or the node unmounts; re-attached automatically on element retag (`sync_retagged_element`).

### 4.2 CSS haptics (Web Haptics API, declarative form)

The CSS syntax is still moving ([CSSWG #13728](https://github.com/w3c/csswg-drafts/issues/13728)):

1. a `haptic-feedback: <effect> <intensity>?` property on state selectors (`button:active { haptic-feedback: align; }`), plus `scroll-snap-haptic`. Superseded.
2. a nested `@haptic <effect> <intensity>` at-rule (July 2026).
3. an event-trigger model on Animation Triggers (`haptic: scrollsnapchanging hint 0.5`, `event-trigger: --t <event>`; August 2026; CSSWG resolved 29 October 2026 to write an Editor's Draft).

No browser ships any of them yet. Our 4-trigger `nv.haptic` table (`PressActivate`, `PressDown`, `LongPress`, `Snap`) aligns directly with this event-trigger model, so a future S7 emitter in `HapticWebSystem::resolve_style` behind `CSS.supports` will map `nv.haptic` cleanly onto native CSS haptics without any schema or API change.

## 5. Toggles on iOS web (C1 only; C2 rejected)

`nativeview-ui::Switch` attaches `nv.haptic` automatically (`PressHaptic::ToggleOn` when unchecked, `PressHaptic::ToggleOff` when checked), so every toggle ticks on every platform:
- Android API 34+ plays `TOGGLE_ON` / `TOGGLE_OFF`; Compose plays `HapticFeedbackType.ToggleOn` / `ToggleOff`.
- iOS native plays `.light` (on) / `.soft` (off).
- Android Chrome plays ascending (`ToggleOn`) / descending (`ToggleOff`) PWM vibrate patterns.
- iOS web attaches the hidden `<input type="checkbox" switch>` overlay lazily via `HapticWebSystem` + `WebTableCaps::DECORATION`, keeping our design-system visuals unchanged.

Option C2 (visible native `<input type="checkbox" switch>`) is rejected per user decision #4.

## 6. Relation to the call-based `HapticsSpec`

The call-based API stays, for programmatic haptics: a success tick after a save completes, haptics from gestures that are not presses, games. It keeps returning `Unsupported` on iOS web (`web/js/host.js`), and that is documented: on iOS web only declarative press haptics work. The press interceptor calls the same backend, so each platform has one style mapping. The press path ignores `Unsupported` silently; the call path reports it to the caller.

## 7. Option A (scripted `label.click()` for iOS 17.4–26.4): rejected

- It only works on iOS ≤ 26.4. That share only shrinks, and iOS 18.7 reportedly has the same restriction.
- It only works inside transient user activation, so it covers exactly the presses that B already covers on every iOS version.
- It adds a second iOS path, with UA-version sniffing, for no lasting coverage.

## 8. Risks

| Risk | Mitigation |
|---|---|
| Overlay breaks event ownership ([INV:web-surface-event-ownership]) or double-fires `Press` | id-less children resolve to the owner; the switch's `click` / `input` / `change` are stopped at the input; wasm DOM test asserts exactly one `Press` per tap |
| Overlay hides nested interactive children, or replaces a native default action (links, submit, `<summary>`) | leaf-only + tag exclusion rules (§4.1), unit-tested; debug warning names skipped nodes |
| Scroll starting on the overlay doesn't scroll, or pinch-zoom breaks | `touch-action: inherit` from the owner; Playwright WebKit touch scroll test plus the device matrix |
| Focus and `:focus-visible` changes | the input is not focusable; the label is not a focus target; owner focus unchanged (iOS doesn't focus buttons on tap anyway) |
| SSR / hydration mismatch | the overlay is never in SSR; decoration children are skipped by hydration pairing and live child reconciliation |
| z-order with top-layer popovers and dialogs, positioned children, `overflow` clips | the overlay lives inside the owner, so it moves with it into the top layer; positioned children with a `z-index` above it simply don't tick (documented) |
| `position:relative` on the owner changes layout | only applied when the store says the owner is `static`; layout-golden test with and without the overlay |
| WebKit closes the trusted-tap path too | the feature degrades to no tick; B still works everywhere else; the Web Haptics API mapping is the long-term path |
| Haptic latency on native (one runtime turn) | measured in S1; prepared generators; a scene-fact host-side fire is the fallback design (§3) |

## 9. Test plan

**Automated**

- `nativeview-haptics` unit and integration tests (`tests/declarative.rs`):
  - the 1-word `nv.haptic` row round-trips all 4 triggers × 12 styles, and `NodeHapticExt` / `view!` writes it;
  - the interceptor fires for **all** input modalities (touch, pen, mouse, keyboard, AT activation);
  - `PressPhase::Down` fires immediately on `PointerDown` (not on `Press`); `LongPress` fires strictly on `ContextMenu` (never on `Press`);
  - disabled subtrees, nested plain inner pressables, and taps lost to scroll or drag (driven through the core gesture arena) stay silent;
  - raw `PointerDown` over a `Press`-only haptic node calls `HapticsSpec::prepare`;
  - `Unsupported` is swallowed and pre-dispatch fires even if an app's `on_press` handler panics;
  - `CountingAlloc` guard: **0 allocations** per press + prepare in steady state across 10,000 haptic nodes (both `SurfaceRuntime` and `ReactiveSurface` Direct-FFI rebind).
- `nativeview-backend-web` unit tests (`tests/decoration.rs`, `src/retag_tests.rs`): the decoration child survives child reconciliation, retagging and hydration (leaf + non-leaf), and is removed per-slot on detach and unmount.
- `nativeview-haptics-web` DOM tests (`tests/overlay.rs`, overlay capability forced on & off):
  - non-iOS attaches 0 overlays and emits 0 `.nv-haptic-host` rules;
  - the overlay appears only on eligible `PressActivate` rows (absent on `PressDown`-only, `LongPress`-only, `Snap`-only, `a`, `draggable`, and nodes with interactive descendants);
  - `.nv-haptic-host` (`position:relative`) is emitted only for `Layout::position == Position::Static`;
  - the switch mirrors `disabled` via watched `Interaction` table;
  - absent from SSR HTML and attaches cleanly post-hydration with 0 mismatches;
  - 10,000 haptic nodes commit and tear down cleanly (0.04 s).
- Browser E2E (`hosts/web-shell/e2e/haptics_overlay.mjs`, headless Chrome CDP, zero npm deps):
  - single trusted click produces 1 root `Press`, 1 switch toggle, and 0 leaked `input`/`change` events;
  - disabled switch stays silent;
  - Tab focus order skips the hidden switch input;
  - `touch-action: inherit` preserves scroll gestures.
- Android (`AndroidDirectOsHostsTest`, Robolectric SDK 34 & SDK 29): verifies `View.performHapticFeedback` constants across all 12 styles, Compose `HapticFeedbackType` adapter (`packages/modules/haptics/compose`), API 29 fallbacks, `prepare`, and honest `UNSUPPORTED`.
- Windows (`hosts/windows-shell/tests/direct_modules.cpp`): verifies all 12 HID Haptic Usage Page 0x0E waveform + intensity mappings, invalid-style rejection, and honest `NV_MOD_UNSUPPORTED` without hardware.

**Measured performance (macOS arm64, Criterion `--quick` + `CountingAlloc`):**

| Path | Median Latency | Allocations |
|---|---:|---:|
| `haptics_press_interceptor/press_to_backend` | 15.14 ns (15.06–15.46 ns) | 0 B |
| `haptics_press_interceptor/press_to_direct_c_abi` | 18.85 ns (18.84–18.86 ns) | 0 B |
| `haptics_press_interceptor/pointer_down_prepare_direct_c_abi` | 21.72 ns (21.71–21.73 ns) | 0 B |
| Steady-state `SurfaceRuntime` + `ReactiveSurface` dispatch (10k haptic nodes) | — | 0 B (`CountingAlloc`) |

**Manual real-device matrix** (physical tactile actuation cannot be observed in automation)

| Device | Expect |
|---|---|
| iPhone, iOS 26.5+, Safari tab | tick on tap of every activation haptic pressable & `Switch`; none on scroll, long press, `PressPhase::Down`-only, disabled, VoiceOver/keyboard activation |
| iPhone, iOS 26.5+, Home Screen web app | same |
| iPhone, iOS ≤ 26.4, Safari | same (does not depend on 26.5 change) |
| iPhone with System Haptics off | silent, no errors |
| iPad Safari | silent, layout and scroll unchanged |
| Android Chrome | single-sourced PWM `vibrate` patterns distinct per style (`Selection`, `Impact*`, `Notification*`, `ToggleOn`/`ToggleOff`, `LongPress`, `PressPhase::Down`); silent with vibration off |
| Desktop Safari, Chrome, Firefox | silent; zero overlay elements in the DOM |
| Native iOS app (SwiftUI host) | cached singleton `UIImpactFeedbackGenerator` / `UISelectionFeedbackGenerator` / `UINotificationFeedbackGenerator`, pre-warmed on `PointerDown` via `prepare`, fires on tap, press-in, long press, and `Switch` |
| Native Android app (Compose / Views host) | `View.performHapticFeedback` (`TOGGLE_ON`, `TOGGLE_OFF`, `LONG_PRESS`, `SEGMENT_TICK`, `CONFIRM`, `REJECT`) respecting system "touch feedback" setting; Vibrator fallback below API 30 |
| macOS app, Force Touch trackpad | `NSHapticFeedbackManager.defaultPerformer` ticks on trackpad/mouse press, keyboard activation, and `Switch` |
| Windows device with haptic pen / haptic touchpad | `SimpleHapticsController` plays `Click`/`Press`/`Release`/`Success`/`Error`; non-haptic Windows PCs return `Unsupported` silently |

## 10. Slices

1. **S0, design doc update:** record all 8 user decisions and resolved multi-trigger/pooling/Windows design in `docs/design/archive/declarative-haptics.md`.
2. **S1, `HapticsSpec` + single-sourced PWM policy + cross-platform style mappings:** add `InteractionHaptic` (`ToggleOn`, `ToggleOff`, `LongPress`), `HapticStyle` (`1..=12`), `interaction`, and `prepare` to `HapticsSpec`; regenerate 6-language ABI (`cargo xtask codegen abi`); update Apple (`core.m` singleton cache + `prepare`), Flutter, C++ `UnsupportedHapticsHost`, `NativeHaptics`, and Web (`nv_policy!` PWM patterns + `host.js` + `host.test.mjs`).
3. **S2, core of declarative press haptics:** 1-word multi-trigger `nv.haptic` sparse table (`PressActivate`, `PressDown`, `LongPress`, `Snap`), `NodeHapticExt` (`haptic`, `haptic_on`, `haptic_for`), `HapticPressInterceptor` (X1 on `SurfaceRuntime` + `ReactiveSurface` automatic pre-dispatch seam), `CountingAlloc == 0` tests, 10k-node scaling tests, and Criterion latency benchmarks.
4. **S3, Android host:** `View.performHapticFeedback` mapping (API 34 `TOGGLE_ON`/`TOGGLE_OFF`/`SEGMENT_TICK`, API 30 `CONFIRM`/`REJECT`, `LONG_PRESS`, `VIRTUAL_KEY`, `KEYBOARD_TAP`, `CLOCK_TICK`) + Vibrator fallback + Compose `HapticFeedbackType` helper + JVM tests.
5. **S4, web decoration child:** `WebTableCaps::DECORATION` + `WebSystemCommitCtx::{set_decoration, clear_decoration}` + live reconciliation & hydration skip + unit tests.
6. **S5, iOS web overlay + `Switch` C1:** `HapticWebSystem` (capability check, lazy creation, bounded DOM pool, shared JS stop-propagation listener, leaf/tag exclusions, disabled mirror, `touch-action: inherit`, static-only `nv-haptic-host`), `Switch` automatic `ToggleOn`/`ToggleOff`, wasm DOM tests, WebKit E2E, and 10k-node scaling tests.
7. **S6, Windows `SimpleHapticsController`:** `packages/modules/haptics/windows/` (WinRT COM ABI via dynamic `combase.dll`, cached controller + waveform table, graceful `Unsupported` fallback), CMake/Cargo/`NativeHaptics` wiring, and parity tests.
8. **S7, future (BACKLOG):** CSS Haptics `resolve_style` emitter behind `CSS.supports` once a browser ships it, and scroll-snap firing on `HapticTrigger::Snap`.

## 11. Resolved decisions

1. **Pointer gating:** ALL presses fire (touch, pen, mouse, keyboard, AT) wherever the platform can play one (including macOS Force Touch trackpad). iOS web keyboard/AT activation cannot tick and is documented.
2. **Styles:** `ToggleOn`, `ToggleOff`, and `LongPress` added to `PressHaptic` and mapped on every platform (`LongPress` fires on `ContextMenu`, never on `Press`).
3. **Phase:** opt-in `PressPhase::Down` (`haptic_on(PressPhase::Down, ...)`) added alongside activation. Degrades to **none** (silent, no overlay) on iOS web because Safari switches only tick on trusted `click`.
4. **Toggles on iOS web:** C1 only (no visible native switch / no C2). `Switch` declares `ToggleOn`/`ToggleOff`, using the lazy hidden switch overlay only on iOS-web-capable engines and removing it when no longer needed.
5. **`prepare` & resource reuse:** `HapticsSpec::prepare` shipped now (called on `PointerDown` over haptic nodes). Native generators are cached process-wide (one per style, never per node); iOS web overlays use lazy per-eligible-node attachment with a bounded recycled DOM pool and one shared JS listener (0 per-node Wasm closures) rather than a roving `pointerdown` overlay to preserve iOS 26.5+ trusted-tap semantics.
6. **Android web intensity:** PWM vibrate timing per style, single-sourced via `nv_policy!`.
7. **Windows:** `Windows.Devices.Haptics.SimpleHapticsController` implemented in `packages/modules/haptics/windows/` with graceful `Unsupported` when no controller is present.
8. **Scroll-snap:** `nv.haptic` encodes all 4 trigger slots (`PressActivate`, `PressDown`, `LongPress`, `Snap`) in 1 word now so snap needs no schema change; snap firing stays in `docs/BACKLOG.md` until core scroll-snap events exist.

## Sources

- WebKit: untrusted forwarded label clicks, [bug 309082](https://bugs.webkit.org/show_bug.cgi?id=309082) (commit `fc1ef83`, shipped in iOS 26.5). The bug text itself was not reachable; the behaviour is confirmed by ios-haptics [PR 12](https://github.com/tijnjh/ios-haptics/pull/12) / [PR 13](https://github.com/tijnjh/ios-haptics/pull/13) and the [Flarum report](https://github.com/flarum/framework/issues/4694).
- [ios-haptics](https://github.com/tijnjh/ios-haptics): v0–v2 used a scripted `label.click()`; v3 (`hapticTrigger`) uses a transparent label overlay with a hidden switch (npm `ios-haptics@3.3.0`, MIT).
- Safari 17.4 `<input type=checkbox switch>`: [WebKit blog, Safari 17.4](https://webkit.org/blog/15063/webkit-features-in-safari-17-4/); [Smashing Magazine](https://www.smashingmagazine.com/2024/05/switching-it-up-html-latest-control/).
- Web Haptics API: [WICG/web-haptics](https://github.com/WICG/web-haptics), [Edge explainer](https://github.com/MicrosoftEdge/MSEdgeExplainers/blob/main/Haptics/explainer.md), [CSSWG declarative haptics #13728](https://github.com/w3c/csswg-drafts/issues/13728) (resolutions of 31 March and 29 October 2026), [WebKit standards position](https://github.com/WebKit/standards-positions/issues/747).
- Software Mansion: [Haptic feedback on the web](https://swmansion.com/blog/haptic-feedback-on-the-web-why-the-web-deliberately-refuses-to-be-as-tactile-as-native-apps/); [Pulsar web SDK](https://docs.swmansion.com/pulsar/sdk/web/).
- Android: [`HapticFeedbackConstants`](https://developer.android.com/reference/android/view/HapticFeedbackConstants), [Compose `HapticFeedbackType`](https://developer.android.com/reference/kotlin/androidx/compose/ui/hapticfeedback/HapticFeedbackType). Apple: [`UIFeedbackGenerator`](https://developer.apple.com/documentation/uikit/uifeedbackgenerator), [`NSHapticFeedbackManager`](https://developer.apple.com/documentation/appkit/nshapticfeedbackmanager). Flutter: [`HapticFeedback`](https://api.flutter.dev/flutter/services/HapticFeedback-class.html).
