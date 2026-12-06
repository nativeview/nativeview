# Declarative press haptics (`haptic(...)` on pressables)

**Design doc, proposal only. Nothing is implemented yet.** It covers option B (declare the haptic on the node) plus option C (a native switch for toggles on iOS web). The call-based `HapticsSpec` stays. Option A (scripted `label.click()` for iOS 17.4–26.4) is rejected (§7).

## 0. TL;DR

- **Problem.** iOS Safari has no `navigator.vibrate`. Its only haptic is the tick of `<input type="checkbox" switch>` (Safari 17.4+). Since iOS 26.5 ([WebKit bug 309082](https://bugs.webkit.org/show_bug.cgi?id=309082)), a scripted click on a label reaches the switch as untrusted, and untrusted clicks play no tick. Only the user's own tap on a label wired to the switch still ticks. So on current iOS a haptic must be attached to the tap target *before* the tap. Our call-based `HapticsSpec::impact()` comes too late: it runs after the click has been dispatched to Rust.
- **Proposal.**
  - Pressables declare `haptic(PressHaptic::Selection)`. The haptics module stores it in its own sparse table `nv.haptic`.
  - **Native platforms and Android web:** a runtime `InputInterceptor` (X1, already shipped with 3 consumers) owned by the haptics module sees the `Press` and calls the existing `HapticsBackend` host ops. Every native host gets the feature through the haptics hosts it already has, with zero new per-host code.
  - **iOS web:** the haptics web leaf renders a transparent `<label>` with a hidden switch inside the pressable element, so the finger itself toggles it. This is the same mechanism as [ios-haptics v3](https://github.com/tijnjh/ios-haptics).
- **New machinery: one.** A generic "plugin decoration child" capability on `WebTableSystem`, with 2 consumers: this overlay and the toggle native switch of §5. No new scene fact, no new Direct-FFI surface, no host-language code for B.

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
    Button { on_press: move |_| save(), haptic: PressHaptic::Impact(ImpactStyle::Light), "Save" }
    Row    { on_press: move |_| select(i), haptic: PressHaptic::Selection, … }
}
```

- **Styles.** `PressHaptic = Selection | Impact(ImpactStyle) | Notification(NotificationHaptic)`, reusing the spec's enums, so each platform has exactly one mapping per style: the host-op mapping that already exists (§4). Whether to add `ToggleOn` / `ToggleOff` (Android API 34 constants) is open question 2.
- **Phase: activation (`InteractionEvent::Press`).** Press is emitted when the core `Tap` recognizer wins the gesture arena: pointer up within slop, or keyboard / assistive activation. Reasons:
  - Firing on activation matches iOS web, where the switch toggles on `click`, so every platform fires in the same phase.
  - It matches Apple's guidance to play feedback when the action happens.
  - It never ticks on a touch that turns into a scroll.
  - A pointer-down phase ("press-in") is out of scope. Native could do it, but iOS web cannot (open question 3).
- **Only pointer-originated presses (touch, pen) fire.** Keyboard, VoiceOver / TalkBack activation and mouse presses don't: a mouse click on a desktop with a Force Touch trackpad already clicks physically, and iOS buttons play no tick on VoiceOver activation either. `Press` carries no pointer type today. The interceptor therefore records the `pointer_type` of the primary `PointerDown` it saw for that node, which it also sees as X1. A keyboard or AT `Press` has no preceding `PointerDown`.
- **Disabled.** A disabled subtree (`LaidOutScene::is_subtree_disabled`) receives no `Press`, so there is no haptic. On iOS web the overlay's switch gets `disabled`, so a tap on a disabled control plays no tick either. The web leaf watches `Interaction`.
- **Long press** is delivered as `ContextMenu` after `long_press_ms` and never as `Press`, so a press-haptic doesn't fire. A separate `haptic_long_press` (iOS context-menu feel) would be its own modifier later. On iOS web it is impossible, because a long press on a label produces no click.
- **Drag, scroll, pointer cancel.** When the `ScrollDrag` / `CapturePan` recognizer wins, `Tap` never emits `Press`, so there is no haptic. iOS web agrees: a tap that turns into a scroll produces no `click`.
- **Without `on_press`, `haptic` is inert**, because the web click listener only resolves `Press` listeners (`sinks.find(.. Press)`). A debug assertion in the modifier reports it.
- **Modifier spelling.** `haptic` is an extension method on the node builder (`NodeHapticExt`, in `nativeview-haptics`, because core never depends on modules). `view!` named arguments lower to builder methods; that an extension trait in scope resolves is to be verified in slice S1.

## 3. Data and placement

| Piece | Where | Why ([backend-slimming](./backend-slimming.md) §3.2 / §4) |
|---|---|---|
| `#[derive(NvTable)] #[nv_table(name = "nv.haptic", storage = "sparse")] struct Haptic { kind: PressHapticKind (u8), style: u8 }` | `packages/modules/haptics/src/table.rs` | Module-owned like `nv.link` (linking) and `nv.text_input`; sparse, so 0 bytes for nodes without it. `PressHaptic` packs into the two `u8`s, so the `Haptic` row is the store form and there is no hand-written owned mirror ([INV:generated-table-values]). |
| `HapticPressInterceptor: InputInterceptor<RuntimeInputCtx>` with kind mask `PRESS \| POINTER_DOWN`; always `PassThrough` | `packages/modules/haptics/src/press.rs`, registered through the runtime builder (`input_interceptor_with_priority`) | X1 already exists with ≥ 2 consumers (`ShortcutsRuntimeInterceptor`, skia-desktop key routing, web keys), so no new extension point is needed. It runs pre-dispatch, so the haptic fires even when the app handler panics or is slow. Steady state: 1 sparse-row probe plus 1 host-op call, 0 allocations (guarded with `CountingAlloc`). |
| Host call | the interceptor owns the module's `Arc<dyn HapticsBackend>` (single binary) or a `DirectHapticsClient` (Direct-FFI app dylib) | The existing `HapticsSpec` host ops; no new ABI. Every platform's style mapping stays single-sourced in its haptics host (§4). |
| iOS web overlay | `HapticWebSystem: WebTableSystem` in `packages/modules/haptics/web` | A module web leaf behind the existing plugin extension point. It is rendering code in Rust (`web_sys`), not `wasm-bindgen` glue, so [INV:web-host-generated-bindings] holds. |
| Plugin decoration child | `WebTableCaps::DECORATION` + `WebSystemCommitCtx::{set_decoration, clear_decoration}` in `packages/backends/web/src/table/` | **The only backend change.** A plugin-owned last child without `data-nv-id`, which live child reconciliation and hydration skip. It is `ExtensionInfra` in `BACKEND_SUBMODULES` with 2 consumers (haptic overlay, toggle native switch §5), justified in a `Placement-Growth:` trailer if the table grows. |

**Why no scene fact and no Direct-FFI addition.** Native hosts never need to know which node has a haptic. The runtime, which owns the store, decides and calls the host op the haptics module already exposes on every platform. The X8 / X9 / X10 rule picks X9 (host ops), and its outbound half already exists. A per-node scene fact would only be needed if a host had to fire the haptic itself before Rust sees the event. Measured latency (S1) decides that. Every haptics host fires asynchronously on the main thread already, and Apple generators stay prepared (`prepare` after each fire), so one runtime turn of latency is the expected cost.

## 4. Per platform

All native rows reuse the existing haptics hosts; the column "new work" is what B adds.

| Platform | OS API per style (existing mapping unless noted) | Degrades | New work for B |
|---|---|---|---|
| **iOS (SwiftUI / UIKit hosts, skia iOS)** | `UIImpactFeedbackGenerator(style: .light/.medium/.heavy/.soft/.rigid).impactOccurred()`, `UINotificationFeedbackGenerator.notificationOccurred(.success/.warning/.error)`, `UISelectionFeedbackGenerator.selectionChanged()`; generators cached and `prepare`d after each fire (`haptics/apple/.../core.m`) | system haptics off → silent (OS) | none. Optional: a `prepare` host op fired on `PointerDown` over a haptic node, to cut first-tap latency after idle (open question 5) |
| **macOS (SwiftUI, skia-desktop)** | `NSHapticFeedbackManager.defaultPerformer.perform(.alignment/.generic/.levelChange, performanceTime: .default)` | Force Touch trackpad only; mouse → silent. Pointer-type gating (§2) already skips mouse presses, and trackpad clicks arrive as mouse, so macOS is effectively silent for B | none |
| **watchOS** | `WKInterfaceDevice.current().play(.click / .directionUp)` | coarse | none |
| **Android (Compose / views)** | today: `Vibrator` + `VibrationEffect.createPredefined(EFFECT_TICK/CLICK/HEAVY_CLICK/DOUBLE_CLICK)`, with `createOneShot` fallback (`AndroidHapticsHost.kt`) | needs the `VIBRATE` permission; ignores the user's "touch feedback" setting | **Recommended change:** prefer `View.performHapticFeedback` on the surface's view. The host op already receives `surfaceToken`. Mapping: `Selection → CLOCK_TICK` (API 34+: `SEGMENT_TICK`), `Impact Light/Soft → KEYBOARD_TAP`, `Medium → VIRTUAL_KEY`, `Heavy/Rigid → LONG_PRESS`, `Success → CONFIRM` (API 30+), `Warning/Error → REJECT` (API 30+). Below API 30, fall back to the current Vibrator path. This respects the system setting and needs no permission. Compose equivalent: `LocalHapticFeedback.current.performHapticFeedback(HapticFeedbackType.*)` (Compose 1.8 adds `Confirm` / `Reject` / `SegmentTick` / `ToggleOn` / `ToggleOff`) |
| **Flutter** | `HapticFeedback.lightImpact / mediumImpact / heavyImpact / selectionClick / vibrate` (`standard-flutter` `FlutterHapticsAdapter`) | notification kinds approximate (Success → light, Warning → medium, Error → `vibrate`) | none |
| **Skia desktop (Windows / Linux)** | `NativeHaptics` → `Unsupported` | silent | none |
| **C++ hosts: GTK / Qt (Linux)** | none: no desktop haptics API (`UnsupportedHapticsHost`) | silent | none |
| **C++ hosts: Windows** | none today. Candidate: `Windows.Devices.Haptics.SimpleHapticsController` (haptic pen and touchpad waveforms `Click` / `Press` / `Release`) | silent | none for B; research item (open question 7) |
| **Web, Android / Chromium** | `navigator.vibrate(frozen pattern)` via `WebHapticsHost` (`web/js/host.js`), called by the same interceptor inside the click's task, so sticky activation holds | desktop Chrome has the API but no motor | none |
| **Web, iOS Safari** | the overlay of §4.1: one system tick for every style | all styles feel identical; no tick for keyboard or AT activation | `HapticWebSystem` + decoration child |
| **Web, other** | `Unsupported`, which the interceptor ignores | silent | none |

### 4.1 iOS web overlay

Rendered by `HapticWebSystem::commit_node` for nodes with an `nv.haptic` row when the overlay capability is on:

```html
<button data-nv-id="42" …>Save
  <label data-nv-haptic aria-hidden="true" style="position:absolute;inset:0;touch-action:inherit;-webkit-tap-highlight-color:transparent">
    <input type="checkbox" switch tabindex="-1" aria-hidden="true" style="position:absolute;width:1px;height:1px;margin:0;visibility:hidden">
  </label>
</button>
```

- **Capability, decided once per document in Rust (`web_sys`).** `'switch' in HTMLInputElement.prototype && !('vibrate' in navigator) && navigator.maxTouchPoints > 0`. This holds on iPhone and iPad Safari (iPad has no Taptic Engine, so the overlay is harmless there). Desktop Safari has no touch points, so it gets no overlay. If Chromium ever ships `switch`, `vibrate` still keeps it on the vibrate path.
- **Event-target mapping.** The label and input carry no `data-nv-id`. `for_each_owned_ancestor` therefore resolves them to the owner node, and `Press`, pointer events and `:active` / `:hover` state rules land on the owner unchanged.
  - The label's activation dispatches a second `click` on the switch. The leaf stops that one in a capture listener on the input, and stops its `input` / `change` too, so the root click listener sees exactly one click (target: the label), form/control systems never see a checkbox change, and the switch has no `name`, so it is never submitted.
  - Ownership follows [INV:web-surface-event-ownership]: the overlay sits inside its owner's element and inside the same `[data-nv-root]`.
- **Leaf-only rule.** No overlay on a node whose subtree holds interactive descendants (links, inputs, nested pressables, text inputs): the overlay would cover them (the [vue-haptics](https://github.com/osaxyz/vue-haptics/pull/14) breakage). Those nodes skip the haptic on iOS; a debug warning names them.
- **No native activation behaviour.** A label has activation behaviour, so it becomes the click's activation target, and the owner's own native default action no longer runs. Hence no overlay on `a[href]`, `button[type=submit]`, `summary`, `details`, form controls, or `draggable` nodes. Our Rust-handled `Press` (router `Link`, `Button`) is unaffected, because it comes from the root click listener, not from a native default action.
- **Accessibility.** Label and input are `aria-hidden`, and the input has `tabindex=-1` and is `visibility:hidden`, so it is not focusable and gets no focus on a label click. The owner keeps its role, name and focusability. VoiceOver activation targets the owner, not the overlay, so it gets no tick, matching native.
- **Scroll and touch-action.** The label inherits the owner's computed `touch-action` (from `Interaction.touch_action`), so `none` on drag surfaces and `manipulation` / `auto` elsewhere stay the owner's choice. ios-haptics needed an explicit `manipulation` fix because its overlay hid the element's own value ([PR 12](https://github.com/tijnjh/ios-haptics/pull/12)).
- **Positioning.** The owner needs a containing block. The leaf adds the shared class `nv-haptic-host` (`position:relative`) only when the owner's computed position is `static`. That is decided from the store's layout style, never by reading the DOM back ([INV:web-no-dom-readback]). The overlay is the last child, so it paints above static siblings; positioned children with a `z-index` keep their area tick-less, which is accepted and documented.
- **Disabled.** `input.disabled = owner disabled` (watched `Interaction`).
- **SSR and hydration.** SSR never emits the overlay: the server cannot know the browser, and emitting it would change activation semantics for every browser. The leaf inserts it after hydration and on live commits, so a tap before hydration plays no tick. Decoration children are skipped by hydration pairing (today hydration treats `data-nv-id`-less children of leaves as plugin content; S3 makes that explicit and covers non-leaves).
- **Lifecycle.** The decoration is removed when the row is detached, the node unmounts, or the element is retagged (`sync_retagged_element` re-adds it). The plugin's own state records insertion, with no DOM read-back.

### 4.2 CSS haptics (Web Haptics API, declarative form)

The CSS syntax is still moving ([CSSWG #13728](https://github.com/w3c/csswg-drafts/issues/13728)):

1. a `haptic-feedback: <effect> <intensity>?` property on state selectors (`button:active { haptic-feedback: align; }`), plus `scroll-snap-haptic`. This is the form in the SWM article, now marked superseded.
2. a nested `@haptic <effect> <intensity>` at-rule that fires when its parent selector starts matching (July 2026).
3. an event-trigger model on Animation Triggers (`haptic: scrollsnapchanging hint 0.5`, `event-trigger: --t <event>`; August 2026). On 29 October 2026 the CSSWG resolved to write an Editor's Draft "using the animation trigger model"; the final spelling is open.

No browser ships any of them. WebKit voiced abuse concerns in the CSSWG minutes and cited the hidden-switch emulation explicitly. Notification-style haptics are a v1 non-goal.

Consequences for this design:

- **It is not a fallback for iOS today.** Safari is the browser that most needs it and the least likely to ship it soon. The overlay stays the iOS path.
- **It confirms the model.** A per-element effect fired by an interaction (activation, snap), routed to the *last input device* (no tick on a mouse device for a keyboard focus change), and never fired on initial load. These are the same rules as §2's activation phase and pointer gating, so `nv.haptic` maps onto it without an API change.
- **The integration point is already the web leaf.** When `CSS.supports` reports the shipped syntax, `HapticWebSystem::resolve_style` emits the rule for nodes with an `nv.haptic` row: a content-addressed class, the same path as state rules, SSR-safe because it is plain CSS. The leaf then skips both the overlay and the interceptor's `vibrate` call on that document, so nothing fires twice. Style mapping: `Selection → tick`, `Impact Light/Soft → hint`, `Impact Medium → tick`, `Impact Heavy/Rigid → edge`, `Notification → edge` (lossy; notifications are out of the CSS v1 scope).
- **It points at the next consumer.** The CSS form covers scroll-snap haptics (`scrollsnapchanging`), which a press-only modifier cannot express. A later `haptic` on snap containers would reuse the same table (a second trigger kind) and the same runtime interceptor on native platforms; iOS web cannot do it, since a snap is not a tap.

## 5. Option C: a native switch for toggles on iOS web

The `nativeview-toggle` web leaf (`ToggleWebSystem`) writes only `role=switch`, `aria-checked`, `data-nv-toggle-*` and a `--nv-toggle-tint` variable onto the `nativeview-ui::Switch` element, whose visuals are our own children. Two ways to make toggles tick:

- **C1 (recommended): toggles get the press haptic automatically.** `nativeview-ui::Switch` sets `haptic(PressHaptic::Selection)`, the platform-native toggle feel. On iOS web, B's overlay then makes every toggle tick, and every native platform fires the host op. The design-system visuals stay unchanged. Cost: one line in `Switch`, plus the decoration child that B needs anyway.
- **C2 (opt-in, later): render a visible native `<input type=checkbox switch>`** as the toggle's decoration child, styled with `accent-color` from the tint and `::thumb` / `::track` (Safari only), with our visual children hidden while it is active. Gain: the true platform control, with its own a11y role and haptic. Cost: visuals diverge between Safari and other browsers and from the design system, and it needs a second checked-state source (the input), which must stay a write-only mirror of `Toggle.checked` (no read-back; its `change` is stopped and re-emitted as `Press`). Worth it only if a "native look on Apple web" mode is wanted (open question 4).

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

- `nativeview-haptics` unit and integration tests:
  - the `nv.haptic` row round-trips, and the modifier writes it;
  - the interceptor fires exactly once per touch or pen `Press` (`MemoryHaptics` log);
  - it does not fire for mouse, keyboard or AT `Press`, for a disabled subtree, for `ContextMenu` / long press, or for a tap lost to scroll or drag (driven through the core gesture arena);
  - `Unsupported` is swallowed;
  - `CountingAlloc` guard: 0 allocations per press in steady state.
- `nativeview-backend-web` unit tests: the decoration child survives child reconciliation, retagging and hydration, and is removed on detach and unmount.
- `nativeview-haptics-web` wasm DOM tests (overlay capability forced on):
  - the overlay appears only on rows that qualify;
  - it is absent on `a[href]`, submit buttons, nodes with interactive descendants and draggable nodes;
  - the switch is disabled while the owner is;
  - a label click gives exactly one `Press` on the owner and no `input` / `change` reaches the root;
  - it is absent from SSR HTML and present after hydration.
- web E2E (`run_e2e.mjs`, Playwright WebKit with `hasTouch`):
  - DOM structure;
  - one `Press` per tap;
  - a touch scroll that starts on the overlay scrolls;
  - Tab focus order is unchanged.
- Each platform host's existing haptics tests cover the style mapping. Android gets new tests for the `performHapticFeedback` mapping and the API < 30 fallback.

**Manual real-device matrix** (haptics cannot be observed in automation)

| Device | Expect |
|---|---|
| iPhone, iOS 26.5+, Safari tab | tick on tap of every haptic pressable; none on scroll, long press, disabled, VoiceOver activation |
| iPhone, iOS 26.5+, Home Screen web app | same |
| iPhone, iOS 26.4 or earlier, Safari | same (B does not depend on the 26.5 change) |
| iPhone with System Haptics off | silent, no errors |
| iPad Safari | silent, layout and scroll unchanged |
| Android Chrome | `vibrate` pattern on tap; silent with vibration off |
| Desktop Safari, Chrome, Firefox | silent; no overlay in the DOM (Safari, Firefox) |
| Native iOS app (SwiftUI host) | `UIImpactFeedbackGenerator` / selection tick on tap |
| Native Android app (Compose host) | `performHapticFeedback`; respects the "touch feedback" setting |
| macOS app, Force Touch trackpad | silent (mouse-type press) |

## 10. Slices

1. **S1, core of B (every native platform and Android web):** `nv.haptic` table, `NodeHapticExt::haptic`, `HapticPressInterceptor`, registration in the host compositions (web-shell, skia-shell, the Swift / Android / Flutter runtime builders), tests, measured press-to-host-op latency. Docs: ADR, CHANGELOG, progress.
2. **S2, Android host:** `View.performHapticFeedback` mapping with the Vibrator fallback (+ Compose `HapticFeedbackType`), tests.
3. **S3, web decoration child:** `WebTableCaps::DECORATION` + ctx API + hydration and reconciliation skip, `BACKEND_SUBMODULES` justification, tests.
4. **S4, iOS web overlay:** `HapticWebSystem` (capability, leaf and tag rules, input event stopping, disabled mirror, touch-action, positioning), wasm DOM tests, WebKit E2E; device matrix sign-off.
5. **S5, C1:** `Switch` sets `haptic(Selection)`; toggle tests.
6. **S6, optional:** `prepare` host op on `PointerDown` (Apple), Windows `SimpleHapticsController` research, C2 if wanted.
7. **S7, when a browser ships CSS haptics:** the §4.2 `resolve_style` emitter behind `CSS.supports`, which then disables the overlay and the `vibrate` path; scroll-snap haptics as a second trigger kind.

## 11. Open questions for the user

1. **Pointer gating:** fire only for touch and pen presses (proposed), or also for mouse, keyboard and AT activation?
2. **Styles:** are `Selection | Impact | Notification` enough, or add `ToggleOn` / `ToggleOff` and `LongPress` (Android 34 constants, an iOS context-menu feel)?
3. **Phase:** activation only (proposed, the only phase iOS web can do), or also an opt-in press-in (`PointerDown`) phase for native platforms?
4. **Toggles:** C1 only (proposed), or also C2, a visible native switch on Safari?
5. **Prepare-on-down for Apple:** worth a new `HapticsSpec::prepare` host op (first tap after idle), or wait for the S1 latency measurement?
6. **Android web intensity:** keep the fixed patterns, or simulate intensity per style with PWM timing as Pulsar does?
7. **Windows:** research `SimpleHapticsController` for pen and haptic touchpads now, or leave Windows silent?
8. **Scroll-snap haptics:** include a snap trigger in the table design now (matching the CSS event-trigger model), or keep v1 press-only?

## Sources

- WebKit: untrusted forwarded label clicks, [bug 309082](https://bugs.webkit.org/show_bug.cgi?id=309082) (commit `fc1ef83`, shipped in iOS 26.5). The bug text itself was not reachable; the behaviour is confirmed by ios-haptics [PR 12](https://github.com/tijnjh/ios-haptics/pull/12) / [PR 13](https://github.com/tijnjh/ios-haptics/pull/13) and the [Flarum report](https://github.com/flarum/framework/issues/4694).
- [ios-haptics](https://github.com/tijnjh/ios-haptics): v0–v2 used a scripted `label.click()`; v3 (`hapticTrigger`) uses a transparent label overlay with a hidden switch (npm `ios-haptics@3.3.0`, MIT).
- Safari 17.4 `<input type=checkbox switch>`: [WebKit blog, Safari 17.4](https://webkit.org/blog/15063/webkit-features-in-safari-17-4/); [Smashing Magazine](https://www.smashingmagazine.com/2024/05/switching-it-up-html-latest-control/).
- Web Haptics API: [WICG/web-haptics](https://github.com/WICG/web-haptics), [Edge explainer](https://github.com/MicrosoftEdge/MSEdgeExplainers/blob/main/Haptics/explainer.md), [CSSWG declarative haptics #13728](https://github.com/w3c/csswg-drafts/issues/13728) (resolutions of 31 March and 29 October 2026), [WebKit standards position](https://github.com/WebKit/standards-positions/issues/747).
- Software Mansion: [Haptic feedback on the web](https://swmansion.com/blog/haptic-feedback-on-the-web-why-the-web-deliberately-refuses-to-be-as-tactile-as-native-apps/); [Pulsar web SDK](https://docs.swmansion.com/pulsar/sdk/web/).
- Android: [`HapticFeedbackConstants`](https://developer.android.com/reference/android/view/HapticFeedbackConstants), [Compose `HapticFeedbackType`](https://developer.android.com/reference/kotlin/androidx/compose/ui/hapticfeedback/HapticFeedbackType). Apple: [`UIFeedbackGenerator`](https://developer.apple.com/documentation/uikit/uifeedbackgenerator), [`NSHapticFeedbackManager`](https://developer.apple.com/documentation/appkit/nshapticfeedbackmanager). Flutter: [`HapticFeedback`](https://api.flutter.dev/flutter/services/HapticFeedback-class.html).
