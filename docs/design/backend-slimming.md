# Backend slimming: moving policy out of the backends, and making the module path the cheapest place for new code

**Design doc.** File: `docs/design/backend-slimming.md`. Baseline: `origin/main` @ `95f4707e9`. This was a read-only analysis; I edited nothing.

## 0. TL;DR

- **The size premise is half wrong.** Production LOC, with `*_tests.rs` and `tests.rs` excluded, is skia **31.7k**, web **18.8k** and headless 0.65k. About 80% of skia and 85% of web is legitimate rendering or platform glue (gpu 9.2k, retained 5.5k, raster 3.7k, CSS/SSR/hydrate around 9k). Line count is a tripwire, not the goal.
- **The real problems:**
  1. **Policy re-implemented per host language.** Six image caches (about 3.4k LOC outside Rust), deep-link queues in 5 languages, Escape/Back close logic in 8 hosts, image-fit placement in 5 languages.
  2. **No generic seam, so the backend is the path of least resistance.** Only 4 extension points exist today, all backend-specific: `SkiaTableSystem`, `WebTableSystem`, `SkiaFrameHook` and the web key interceptor. Native hosts have none, apart from Direct-FFI host-ops.
- **The fix has three parts:**
  1. **Nine named extension points, mostly in `nativeview-engine`/`nativeview-runtime`.** Each must ship with at least 2 consumers. The work in flight is the first consumer: TopLayerIndex/close-request goes into the `SceneFacts` and `DefaultAction` extension points, the runtime timer into `FrameParticipant`, pointer norm into `PointerGeometry`, and StyleCascade into `CascadeLayerSource`.
  2. **`nv new module` scaffolding.** It also makes Direct-FFI spec registration discovery-based, so registration needs zero edits.
  3. **Inverted-default guards.** A backend submodule allowlist, derived capability-name bans, backend and host LOC ratchets, and a detector for hand-copied host policy.
- **Net effect, honest numbers:** skia 31.7k → about 23.4k (−26%), web 18.8k → about 16.2k (−14%). Native hosts shrink by about 3.5k to 4.5k LOC across 6 languages.

---

## 1. Premise check (adversarial)

| Premise | Verdict | Consequence |
|---|---|---|
| "Backends are too big" | **Mostly false.** gpu/retained/raster/text/CSS/SSR are rendering. | The LOC ratchet is a drift alarm, never a target ([no-metric-for-its-own-sake]). |
| "Logic in backends should move" | **True for state machines that native hosts re-implement** (image, pointer, close, echo, drag). False for DOM/CSS emitters of core tables. | Move only what has (or will have) a second consumer, outside one rendering technology. |
| "Move `aria.rs` into `packages/modules/accessibility`" | **Rejected.** SSR must emit ARIA without an optional module, and backends must not depend on modules [INV:module-and-host-boundaries]. | It stays as web glue. Only its token tables become generated. |
| "Image cache is an optional capability (c)" | **Rejected.** `Image` is a core table, and every renderer needs it. | It is a core primitive in `packages/core/resources` (b), not a module. |
| "Forbidding backend growth is enough" | **False** (the user is right). Today a module leaf needs a backend hook first, so the backend is cheaper. | The extension points and scaffolding (§3) are the main deliverable. Guards only close the back door. |
| "Hosts can always call Rust for policy" | **Mostly.** Flutter web and pure-Dart/TS paths can't use `dart:ffi`. A launch deep link arrives before the runtime/app dylib exists. | Policy lives in host-linked Rust staticlibs, not the app dylib. Vector conformance stays only for an explicit no-FFI allowlist. |
| "Generic extension points are free" | **False.** There is a speculative-generality risk. | Every extension point lands with ≥2 real consumers, one of them in-flight work, or it does not land [INV:extension-point-has-consumers]. |

---

## 2. Inventory

Classes:

- **a:** backend rendering or platform glue (stays).
- **b:** core engine primitive.
- **c:** optional capability module.
- **d:** test tooling.

LOC is production, excluding test files.

### 2.1 `nativeview-backend-skia` (31,689 prod)

| Submodule | LOC | Class | Target | Notes |
|---|---|---|---|---|
| `gpu/` (prod part) | 9,233 | a | stays | Metal/Vulkan/D3D12/Ganesh, [INV:gpu-context-loss-drop-order] |
| `retained/` | 5,486 | a | stays | compositor, sync, replay |
| `raster/` (minus inspector/hud) | 3,567 | a | stays | |
| `text_paragraph/`, `text.rs`, `text_cache.rs`, `font.rs` | 2,663 | a | stays | cosmic-text shaping glue |
| `display_list`, `paint_op`, `lib`, `text_input.rs` (display-list emission) | 1,444 | a | stays | |
| `scroll.rs`, `scroll_physics.rs`, `hit_test.rs` | 462 | a | stays | already thin delegates to `nativeview_layout::LaidOutScene` |
| `table_system.rs` | 315 | a (extension infra) | stays | `SkiaTableSystem` |
| `frame_hook.rs` | 399 | b (infra) | `nativeview-runtime::ext::frame` (`FrameParticipant`); skia keeps an adapter of about 60 lines | the runtime timer (core controls C) is the first consumer |
| `image_cache/{lru,cache_state,worker,lookup,clock,mod}` | ~1,983 | **b** | `packages/core/resources` → `nativeview-resources::image` (state machine + worker) | same algorithm as 5 host copies (§2.3, F2) |
| `image_cache/{png,png_rows,png_chunks,data_uri}` | ~1,783 | **b** | `nativeview-resources::decode` (pure-Rust fallback decoders, feature `decode`) | native hosts keep platform decoders (platform-native first) |
| `image_cache/placement.rs` | 278 | **b** | `nativeview-layout::image_place` → published as a scene fact | duplicated in Swift, Dart, Java, Kotlin (F3) |
| `slab_lru.rs` | 609 | **b** | `nativeview-store::lru` | generic container; used by gpu, text and image |
| `focus.rs`, `text_bidi.rs`, `text_grapheme.rs` | 1,021 | **b** | `nativeview-engine::editing` (caret, selection, BiDi navigation, IME state) over a backend `TextGeometry` trait (~150 lines stay in skia) | editing is split today between skia `focus.rs` and skia-shell `text_edit.rs` |
| `interaction.rs` | 221 | **b** | `nativeview-layout::interaction` (pseudo-state, capture owner) | coordinate with StyleCascade (state layer) |
| `inspector.rs`, `inspector_build.rs`, `raster/{inspector,hud}.rs`, `gpu/skia_inspector.rs` | 1,239 | **c** | `packages/modules/inspector/skia` (`nativeview-inspector-skia`) via `PaintLayer` | keeps the "8 B / 1 branch when off" property |
| `golden/` | 1,136 | **d** | `packages/tools/golden` (`nativeview-golden`, dev-dependency only) over a `RgbaView{w,h,stride,&[u8]}` | reusable by macOS parity bitmaps and web CDP screenshots |
| `oracle_display_list.rs` | 645 | **d** | `src/retained/oracle_display_list.rs`, a `#[cfg(test)]` child of its only user (S1: `tests/support` would have made ~12 crate-private items public) | already `#[cfg(test)]` |

Skia after the moves: about **23.4k** (−8.3k).

### 2.2 `nativeview-backend-web` (18,805 prod)

| Submodule(s) | LOC | Class | Target |
|---|---|---|---|
| `css/`, `css.rs`, `stylesheet*`, `patch_css`, `state_css`, `layout_ext_css`, `media_css` (incl. `@container`) | 3,202 | a | stays. With StyleCascade, `state_css` and `media_css` become one emitter over `CascadeLayerSource` |
| `wasm_dom*`, `dom_move`, `html`, `sanitize`, `aria.rs` | 1,605 | a | stays. `aria_haspopup_str` and similar token tables become generated from `nativeview-tables` keyword derives |
| SSR/SSG/stream/hydrate/snapshot/event_replay/microtask | 4,099 | a | stays |
| `events*`, `native_events`, `pointer_dom`, `scroll_dom`, `visual_viewport`, `overlay_anchor`, `focus_recovery` | 3,575 | a | stays (`focus_recovery` already calls `nativeview_engine::resolve_focus_recovery`). `pointer_dom` norm code shrinks to a `PointerGeometry` impl |
| `drag_dom.rs`, `drag_dom_targets.rs` | 925 | a | stays (DOM listeners) |
| `drag_state.rs` | 435 | **b** | `nativeview-engine::drag` (accept mask, enter/leave diffing, dropped-file LRU). skia-shell `drag.rs` `drag_node_accepts` re-implements it (F7) |
| `input_attrs.rs` | 241 | a + **b** | the IME guard stays; echo suppression (`InputSyncTracker`, ~100 lines) → `nativeview-engine::controlled_input` + scene fact (F8) |
| `key_events.rs` | 642 | a + **b** | interceptor registry (~250) → `nativeview-engine::ext::input`; Enter-submit / arrow-owner / Escape-prevent policy (~250) → runtime key disposition (core controls C); DOM listener (~140) stays |
| `table_system*.rs`, `lib.rs` | 2,348 | a (extension infra) | stays |
| `inspector.rs`, `inspector_dom.rs`, `inspector_dom_view.rs` | 1,638 | **c** | `packages/modules/inspector/web` via `DomOverlayLayer` |
| `select_parity.rs` | 165 | **d** | `packages/tools/test-support` (`nativeview-test-support::web_fixtures`) |

Web after the moves: about **16.2k** (−2.6k).

### 2.3 Policy families duplicated per host

These are the real cost.

| ID | Family | Implementations (LOC) | Class | Target |
|---|---|---|---|---|
| F1 | Escape/Back close + topmost modal | skia-shell (done), Qt (`NvQtHost:57`, `NvQtWidget`, `NvQtQuickInput`), GTK `NvGtkInput:593`, Win `NvWinHost:766`, Apple `handleEscapeKey` (`ViewBase.mm:129/134/174`), Android `handleBackOrEscape`, Compose, SwiftUI, Flutter: **8 hosts** | b | runtime close request (landed, `9d5d253c8`) + scene facts |
| F2 | Image cache: bucket, LRU, generation fence, waiters, parking, backoff, trim registry | Rust 1,983; Swift `NvImageCache`/`Lru`/`Decoder` 1,092; ObjC++ `NvAppleImageCache` 532; Java `NvBitmapCache` 564; Dart `scene_image_cache` 381; GTK `NvGtkMedia` 300: **6 implementations, about 2.9k non-Rust** | b | `nativeview-resources::image` behind a Direct-FFI policy API |
| F3 | Image fit/position placement | Rust `placement.rs`, Swift `NvSceneCanvasView`/`NvSceneNodes`, Dart `scene_painter`, Java `NvViewStyle`, Kotlin `NvScene`/`NvSurface`: **5** | b | `nativeview-layout` → scene fact `image_dest_rect` |
| F4 | Pointer target-local normalisation and capture owner | web `pointer_dom`, skia-shell `pointer.rs`; missing on 6 native hosts | b | runtime (core controls C) + `PointerGeometry` |
| F5 | Deep-link queue (validate, 16-FIFO, broadcast, launch replay) | Rust contract, C++ `IncomingUrls`, Swift, Dart, Java: **5 languages** | c (linking) | Rust inbound C ABI in the linking module's host staticlib |
| F6 | Scrim/backdrop constants and closed-overlay ancestor walks | Win `NvWinVisualTree`, GTK `NvGtkReconciler`, Qt `NvQtSGBuilder`, … (BACKLOG) | b | scene facts (`backdrop_color`, `top_layer_states`: landed, adoption pending) |
| F7 | Drag accept mask + enter/leave | web `drag_state`, skia-shell `drag.rs:213` | b | `nativeview-engine::drag` |
| F8 | Controlled-input echo suppression | web `input_attrs`, skia-shell `input.rs`, GTK `NvGtkReconciler`, Apple `ComponentHost+Session`: **4** | b | per-TextInput `value_generation` scene fact |
| F9 | Platform keycode → W3C key-name vocabulary | skia-shell `key_code.rs`, `nv/windows/key_map.hpp`, GTK, Qt, `AndroidKeys.java`, Apple: **6** | a (mapping), b (vocabulary) | mapping stays per host; output names come from generated `NvKeyName` constants |
| F10 | Layout inspector | skia + web backends | c | `packages/modules/inspector` |
| F11 | TV / gamepad key routing | already `nativeview-tv-web` through the key interceptor | — | proof that the extension point works (it prevented one family) |
| F12 | `CountingAlloc` test support | 4 crates (BACKLOG) | d | `nativeview-test-support` |
| F13 | Golden diff | skia backend only; macOS/Apple parity bitmaps use their own comparisons | d | `nativeview-golden` |

Also worth noting: `hosts/skia-shell` is 20.9k LOC, with 8.9k in `window/`. Its `keyboard.rs`, `pointer.rs`, `drag.rs` and `input.rs` hold F1, F4, F7 and F8 policy, so it is the biggest host-side violator of the "hosts contain no library code" rule.

---

## 3. Making the module path the cheapest path

### 3.1 Why the backend wins today

To add capability X with a web and skia leaf, an agent currently needs:

1. A new backend hook. There are only 4, and none for resources, a11y, paint layers or the frame clock outside skia.
2. Manual `Cargo.toml` workspace members (an explicit list).
3. A manual `BUILTIN_DIRECT_SPECS` entry.
4. Hand-written Swift/Kotlin/C++/Dart leaves.
5. README and doctest hooks for `check_crate_readmes_and_doctest_hooks`.
6. Tests.

That is about 6 files of boilerplate across 3 or more crates before the first line of logic. A file in `packages/backends/skia/src/` costs one file. The module path has to cost **≤ 1 command + the logic**.

### 3.2 The extension points

Rules for every extension point:

- It lives in a crate that backends already depend on (`nativeview-engine`, `nativeview-layout`, `nativeview-store`) or in the runtime.
- It has a dense, slot-indexed registry built at registration.
- Steady-state dispatch makes 0 allocations.
- When empty it costs one predicted branch.
- It ships with ≥ 2 consumers.

| # | Extension point (crate::path) | Shape | Dispatch cost | First consumer (in flight) | Moves behind it | Families prevented |
|---|---|---|---|---|---|---|
| X1 | **`InputInterceptor`** (`nativeview-engine::ext::input`) | `fn intercept(&mut self, ev: &ValidatedEvent, geo: &dyn PointerGeometry) -> Disposition`, plus a `kind_mask: u32` per entry | empty: 1 branch. Else, per entry, 1 AND on the mask and 1 indirect call only when it matches. 0 alloc. Registration order = priority; ids as today | **key disposition** (core controls C): `Disposition {PassThrough, Consumed, ConsumedPreventDefault}` replaces `WebKeyDisposition` | web `key_events` registry; `nativeview-tv-web`; skia-shell keyboard routing | F11 + future key/gamepad/remote capabilities |
| X2 | **`DefaultAction`** (`nativeview-engine::ext::input`) | runs on events that are **unconsumed** after dispatch, with the same signature | as X1 | **close request** (portals round): `close_request_events` becomes built-in handler #0, ordered statically, not `dyn` | web Enter-submit, arrow-owner, `should_prevent_default_close_key` | F1 (8 hosts) |
| X3 | **`PointerGeometry`** (`nativeview-engine::ext::input`) | `fn local_rect(&self, NodeId) -> Option<Rect>`. Default impl reads `LaidOutScene`; web impl reads DOM rects | 1 indirect call per pointer event with a capture owner or norm request; no call otherwise | **pointer norm** (core controls C): the runtime fills `push_pointer_ex_norm` for every host | web `pointer_dom` norm, skia-shell `push_mouse(..capture_owner)` | F4 (6 hosts that lack it) |
| X4 | **`FrameParticipant`** (`nativeview-runtime::ext::frame`) | `advance(dt)->bool`, `needs_next_frame` cached in a `u64` active bitmask | idle: 1 load + test. Active: k indirect calls | **runtime timer** (core controls C) | `SkiaFrameHook` (becomes an adapter), `nativeview-motion-skia`, scroll momentum tick | any future animation or timer capability (avoids a per-backend clock) |
| X5 | **`ResourceLoader`** (`nativeview-resources`) | `ResourceKind:u8` → dense `[Option<Box<dyn Loader>>; K]`. The cache state machine is shared; the leaf supplies `decode()` and `upload()` | hit: one LRU probe, no loader call, 0 alloc. Miss: 1 indirect call + worker enqueue (preallocated ring) | image cache (`95f4707e9` tests move with it) | skia `image_cache/` (4.0k), every host cache through the X9 policy API | F2, F13-trim; fonts next |
| X6 | **`PaintLayer`** (skia infra, allowlisted) / **`DomOverlayLayer`** (web infra) | fixed slots `[Option<Box<dyn PaintLayer>>; 3]` (Underlay, Overlay, Debug), post-scene | 3 null checks per frame | inspector (both backends), drag preview | `inspector*`, `raster/hud`, `gpu/skia_inspector` | F10 |
| X7 | **`CascadeLayerSource`** (`nativeview-layout::style`) | modules contribute rule layers into the StyleCascade order `base → @media → @container → state → [module layers]`. Web emits CSS from the same list; native cascades read it | per responsive node, existing memo; module layers are sparse (0 cost for nodes without rules) | **StyleCascade / `@container`** | `media_css` + `state_css` unify into one emitter | prevents a per-backend `@media`/state re-implementation (e.g. BACKLOG: OS-widget hosts miss visual overrides) |
| X8 | **`SceneFacts`** (`nativeview-abi::scene_facts`) | `NvSceneView.facts: *const NvSceneFact` table of `{fact_id: u64 (xxh64), stride: u32, count: u32, ptr}`, 24 B each, ≤ 16 entries. Facts are declared once in a Rust registry; codegen emits typed accessors for all 5 SceneReaders (C++, Swift, Java, Dart, TS) | the reader resolves id→ptr once per frame (≤ 16-entry scan); per node `ptr[id*stride]`, the same as `top_layer_states` today. New facts need no `NvSceneView` layout change | **`top_layer_states`** (replaces the ad-hoc `_reserved_ptr`) and `close_target: NodeId` (new: Android predictive-back needs to know whether Back will be consumed *before* dispatch) | `backdrop_color`, `image_dest_rect` (16 B/image node), `value_generation` (4 B/TextInput) | F1, F3, F6, F8 |
| X9 | **Direct-FFI host ops, both directions** (`nativeview-codegen` hybrid) | existing `NvMod<Name>HostOps` (runtime→host) plus new **inbound policy APIs**: C functions in a host-linked Rust staticlib, generated bindings per language | 1 C call (~2–5 ns). Swift/Kotlin JNI ~20–40 ns. 0 alloc (caller-owned buffers, slab handles) | deep-link `IncomingUrls` (the C++ version exists, so it becomes the Rust one) | image-cache policy calls from hosts; linking queue | F2, F5 |
| X10 | **`nv_policy!` constants** (`nativeview_abi::policy`, emitter `nativeview-codegen::abi::policy`) | one generic generator replacing the ad-hoc image-policy generator and the linking contract's constants; emits C/Swift/Java/Kotlin/Dart/TS constants for each family's listed consumers, and the detector's manifest is the same registry (§4). Conformance vectors (linking queue script, top-layer cases) stay separate: they are behaviour tables, not constants | 0 runtime cost | image constants (`dabd05692`), linking vectors (`06ddfb002`) | `NvKeyName` vocabulary, overlay flag values | F9, and the constant halves of F2/F5 |

**Prevention tally** across the 13 families:

| Extension point | Families |
|---|---|
| X8 | 4 (F1, F3, F6, F8) |
| X2 | 1 (F1) |
| X3 | 1 (F4) |
| X5 | 1 (F2) |
| X9 | 2 (F2, F5) |
| X10 | 1 (F9) |
| X6 | 1 (F10) |
| X1 | 1 (F11, already proven) |
| Test-support crates | 2 (F12, F13) |
| None | F7 (a plain core primitive, no extension point) |

**12 of 13** families had a natural home that did not exist when they were written.

**Rule for choosing between X8, X9 and X10:**

| What the policy is | Mechanism | Why |
|---|---|---|
| Pure constants or tables | X10 (codegen) | zero runtime cost; the detector enforces it |
| Per-frame facts the runtime already derives | X8 (scene fact) | zero-copy; bytes per node only for the nodes that have it |
| A stateful machine fed by host-originated inputs (image requests, inbound URLs) | X9 (inbound C ABI) | one implementation; per-call FFI cost, no per-frame cost |
| Targets that cannot FFI (Flutter web, pure TS) | X10 vectors + a conformance test | allowlisted by name in `NO_FFI_TARGETS` with a reason |

### 3.2a X1–X3 as landed (S3)

Live code changed the plan in five places:

- **One shape, generic context.** `InputInterceptor<Cx>` and `DefaultAction<Cx>` are `fn(&mut self, &ValidatedEvent, &mut Cx) -> Disposition`. The plan's `geo: &dyn PointerGeometry` argument had no consumer; `Cx` carries what the host knows instead (Web: `WebKeyContext` = multiline target, owned arrow axes, surface root; skia-shell: the `DesktopSession`). One registry, `InputChain<dyn Trait<Cx>>`, serves both traits (`InterceptorChain` / `DefaultActionChain`): `InputKinds` (`EventSet<InteractionEvent>`) mask per entry, `InputHookId` ids, `run` (`&mut`) and re-entrant `run_shared` (`RefCell`, the old Web registry semantics).
- **`Disposition` has three variants.** `PreventDefaultContinue` had no producer and was deleted; `ConsumedAllowDefault` is `Consumed`.
- **Consumers.** X1: `nativeview-tv-web` and skia-shell (inspector toggle, close-key drag cancel, close-key inspector exit, `Tab` traversal as 4 registered interceptors in a shared `Rc<RefCell<InterceptorChain>>` run through `intercept_shared`, so an interceptor may register or dispatch a nested key down while it runs). X2: `nativeview_layout::CloseRequestAction` (#0, called statically by `dispatch_routing_close_request`) and `nativeview-tv-web` (Back → overlay dismissal, registered on the Web backend; it now runs after the app's unconsumed `KeyDown`, the HTML CloseWatcher order: a behaviour change). X3: `SceneGeometry` (runtime), `SkiaPointerGeometry` (skia-shell), `ActivePointerCapture` (Web). `annotate_pointer_norms` is generic over the geometry (static dispatch, 0 indirect calls). The consumer guard counts a production impl in a crate other than the declaring one whose trait path resolves to the declaring crate; a statically ordered built-in (#0) counts like a registered hook. The Web `Escape` `preventDefault()` is not a `DefaultAction`: it acts on a key the app *consumed*, the opposite of the trait's contract.
- **"Unconsumed" without widening the C ABI.** The C ABI keeps `DispatchResult::CLOSE_REQUEST` (one bit), which is all #0 needs: the funnel cuts a batch after every close key, so each dispatched part holds at most one close key as its last event and the bit names it; the routed `close` follows the last *unconsumed* close key (still one `close` per batch: the scene is not re-laid out in between). The one other default action is on the in-process Web path, which reads `ReactiveSurface::take_unconsumed_key` (the batch's last key down) through `WebBackend::report_key_unconsumed`; `report_close_request` is gone.
- **Web keeps no TV token; one key order.** `WebKeyEventInfo` is gone. Every Web key down, live, synthetic or replayed, takes `WebKeyHooks::run` (interceptors → app → default actions, a reused one-key batch, zero allocations once warm): the DOM listener, `WebKeyDispatcher::key_down` (synthetic keys: `nativeview-tv-web` sends gamepad `B` as `KeyDown("GoBack")`, app-first like a remote's Back) and `WebBackend::run_key_down(&WebKeyDown, app)` (tests, benches, recorded input). A consumed close key prevents the browser default (`should_prevent_default_close_key`); an interceptor marks its platform's other close keys through `WebKeyContext::close_request` (TV vendor Back: Tizen `10009`, `XF86Back`, `BrowserBack`, Xbox `GamepadB`), so a Back the app consumed never also navigates history, while an unhandled one keeps the browser's default.

### 3.2b X8 as landed (S4)

- **Facts:** `top_layer_states` (per node `u8`), `close_target` and `topmost_modal` (scalar `NodeId`), `box_kinds` (per node `u8`, landed in `58fd09d14`) and `focusable` (per node `u8`, max 1, `8ba00086c`), all registry entries before S4 finished. The table itself, ABI v12 and the five generated readers had landed with the portals round; S4 finished the registry, scaffolding, guard and measurements.
- **No `backdrop_color` fact.** The scrim color belongs to one open overlay item (`NvOverlayItem::backdrop_color` with `BACKDROP_SCRIM`), like `anchor_node_id`; a per-node fact would be a sparse copy and a scalar one a copy of the topmost item. F6 hosts read the item field.
- **Append-only registry:** `scene_facts!` declares the enum, `ALL` and the specs from one entry list, and the identity derives from the name, so a new fact is one appended block. The runtime derives every fact in one `source` match that publishing and the drift check share (before: two matches): a borrowed live column, a scalar, or a column derived into a grow-only buffer the publisher owns.
- **Rust reader:** `SceneReadGuard::facts()`, resolved once at acquire with the host resolvers' rules (the sixth reader; Rust hosts that own a `LaidOutScene` read it directly and need none).

### 3.2c Browser leaves of `impl = "host"` modules (ADR-018)

A module's web leaf reaches the browser only through its generated `export_<snake>_web_host!`
binding over a checked `web/js/host.js` ([INV:web-host-generated-bindings]); the shared
runtime is `packages/framework/hybrid-web` (core may not depend on `wasm-bindgen`). Backends and
hosts never carry module browser glue.

### 3.3 Scaffolding: `nv new module`

`cargo run -p nativeview-cli -- new module <cap> --leaves web,skia,apple,android,cxx,dart [--spec direct] [--ext input,paint,resource,facts,cascade]`

This lives in `packages/tools/scaffold/` (`nativeview-scaffold`, shared by `nativeview-cli` and the roundtrip guard so the guard never builds the CLI) as templates embedded with `include_str!`. It writes:

1. `packages/modules/<cap>/` root crate: spec-only, zero backend deps, with README and doctest hook.
2. `spec/<cap>.nv.rs` when `--spec direct` is passed.
3. A leaf crate per Rust leaf, implementing the requested extension-point traits with a `pub fn register(reg: &mut <Registry>)` stub and a test.
4. Host-language leaves: `apple/Package.swift` + Swift source, `android/` Gradle module, `cxx/CMakeLists.txt`, `dart/pubspec.yaml`, each importing generated bindings.
5. Tests:
   - a zero-alloc test using `nativeview_test_support::CountingAlloc`;
   - a contract-vector test when the module declares an `nv_policy!` family;
   - a smoke registration test per leaf.
6. Sorted insertion into the root `Cargo.toml` `members`.
7. A `docs/progress.json` entry at L0.

Registration needs zero edits:

- `BUILTIN_DIRECT_SPECS` is **deleted** (landed). `nv codegen abi` discovers `packages/modules/*/spec/*.nv.rs` (`nativeview_codegen::discover_direct_specs`) and reads the Swift target from `[package.metadata.nativeview] swift_target` in the module root `Cargo.toml`. [INV:direct-ffi-specs-discovered] checks the guard's own walk against that discovery (a misplaced spec or missing metadata fails).
- Companion: `nv new scene-fact <name> --stride <n>` adds the X8 registry entry, all 5 reader accessors (generated) and a layout `const assert`.

Anti-rot: `arch-invariants/tests/module_scaffold_roundtrip.rs` renders a table module and a Direct-FFI module with every leaf into `target/tmp/scaffold-probe/` [INV:module-scaffold-roundtrip]. The default test checks them structurally (parse, size, README / doctest, bench and alloc guards, module tree, placement fingerprints, sorted workspace edits) in a few seconds; the ignored one (full `check-all`) runs Clippy `-D warnings` and the tests of the generated crates in a probe workspace whose dependencies point at the real crates (shared `target/`, ~1.5 min warm) plus `codegen abi` / `--check` on it.

Target: a new module is green under `test_changed` within about 5 minutes of the command.

---

## 4. Guards (inverted default)

They go in a new `packages/tools/arch-invariants/src/placement/` with `{mod, backend_allowlist, capability_names, loc_ratchet, host_policy, ext_consumers}.rs`, registered in `lib.rs`. Tags go into AGENTS.md and architecture.md for `spec_registry`.

| INV id | Rule | Mechanics |
|---|---|---|
| **[INV:backend-submodule-allowlist]** | Every top-level `src/<name>.rs` and `src/<name>/` in `packages/backends/*` matches an entry in `BACKEND_SUBMODULES: &[Entry{krate, path, kind: Rendering \| PlatformGlue \| ExtensionInfra \| Pending{slice, target}, why}]`. Anything unknown fails. | `why` is ≥ 24 characters and a non-Pending `why` contains no banned token. Test-ness comes from the module tree (a file reached only through `#[cfg(test)]` modules), at any depth; unreached `src/` files fail. Each `Pending` entry carries a production-LOC ceiling. The table only shrinks against `origin/main` (`placement::growth`: a new / reclassified row or raised ceiling needs a `Placement-Growth:` commit trailer), and a stale entry must be deleted. |
| **[INV:backend-no-capability-names]** | No file, `mod`, `pub struct/enum/trait` name under `packages/backends/*/src` contains a banned token. | Derived tokens: every dir under `packages/modules/*` in snake case, so new modules extend the ban automatically. Static tokens: `image_cache, golden, deep_link, inspector, drag_state, lru, gamepad, tv`. An exception table with reasons, e.g. `("skia","raster/canvas.rs","SkCanvas wrapper, not nativeview-canvas")`, `("skia","slab_lru")` → Pending. |
| **[INV:backend-prod-loc-ratchet]** | `BACKEND_PROD_LOC = [("skia",31_689),("web",18_805),("headless",651)]` | Fails when current > ceiling. Also fails when current < ceiling − 250, so the ceiling must be lowered in the same commit. Reuses `hygiene::check_production_file_sizes` counting (excludes tests, `#[cfg(test)]` bodies and generated files). |
| **[INV:host-prod-loc-ratchet]** | The same for each `hosts/*` and `packages/core/host-*`, all languages, excluding `*.generated.*`, tests, e2e and build. | Baselines from §2.3, e.g. skia-shell 20,912, swiftui-kit 15,634. |
| **[INV:host-policy-single-source]** | (1) **Constant detector:** the manifest is every constant of the registered `nv_policy!` families (`nativeview_cli::policy_registry::POLICIES`, the list `nv codegen abi` renders). (1b) **Consumer reads:** each family lists its consumers (language + path prefix); each must mention every generated symbol, qualified (`Nv<Family>Policy.member` / `NV_NAME`), in production code outside comments and strings (a lexical check: a mention, not proof the value reaches the logic; `POLICY_READ_GAPS` holds the known gaps). A light lexer (strips comments and strings) over Swift/Kotlin/Java/C/C++/ObjC/Dart/TS in hosts, `host-*` and module leaves flags any literal equal to a *distinctive* manifest value (not in `{0,1,2,4,8,16,32,64,100,255,256,1000,1024}`), and any `ident = literal` where the normalised identifier shares ≥ 2 stems with a manifest name, unless the line references the generated symbol. (2) **Family fingerprints:** `POLICY_FAMILIES = [{family:"image-cache", owner:"packages/core/resources", pattern:r"class\s+\w*(ImageCache\|BitmapCache\|ImageLru)"}, {family:"close-request", pattern:r"handleEscapeKey\|handleBackOrEscape\|keyCode\s*==\s*53"}, {family:"deep-link-queue", pattern:r"PendingUrl\w*\|IncomingUrls"}, {family:"image-fit", pattern:r"(?i)objectFit\|ImageFit\s*\.\s*(cover\|contain)"}, …]`. A match outside `owner` + generated files + `NO_FFI_TARGETS` fails. | Today's matches start as a baseline list with `slice` ids, and the list may only shrink. No inline silencing comments; exceptions live centrally with reasons. |
| **[INV:extension-point-has-consumers]** | Every `pub trait` under `nativeview-engine::ext`, `nativeview-runtime::ext`, `nativeview-resources`, `nativeview-abi::scene_facts`, plus `SkiaTableSystem`, `WebTableSystem` and `PaintLayer`, has ≥ 2 non-test impls or registrations in the workspace. | `syn` scan over `RepoIndex`. |
| **[INV:scene-facts-registered]** | Every `NvSceneFact` id is declared once as an `nativeview_abi::SceneFact` variant, and all 5 readers expose a generated accessor. No new `_reserved_*` pointer reuse in `NvSceneView`. | Landed (ABI v12): registered repository guard `scene_facts_guard::check_scene_facts_registered` (registry parsed from `scene_facts!`, one publisher `source` arm per fact, no `"nv.fact.*"` or fact-id literal outside the registry and generated files, resolver calls) with mutation tests, plus codegen reader parity in `tests/scene_facts_invariants.rs`; `nv new scene-fact` output is judged by the scaffold round trip. |
| **[INV:module-scaffold-roundtrip]** | §3.3. | Landed (S2): `arch-invariants/tests/module_scaffold_roundtrip.rs`; structural test always, build/lint/test/codegen test `#[ignore]`d and run by full `check-all`. |
| (existing) `check_core_backend_module_deps` | Unchanged: direction only. | Complemented, not replaced. |

---

## 5. Slices

Order matters. Each slice can land and be verified on its own.

| # | Slice | Δ LOC | Verifies with | Conflicts with work in flight |
|---|---|---|---|---|
| S0 | Guards in **ratchet mode**: allowlist with today's snapshot (`Pending` for §2 rows), capability bans, both LOC ratchets, `POLICY_FAMILIES` baseline | +600 tooling | arch-invariants suite; mutation tests (add a dummy `image_cache2.rs` → fail) | none. **Land first**, so drift stops immediately |
| S1 | `nativeview-test-support` (CountingAlloc ×4 dedupe, `select_parity` fixtures) + `nativeview-golden` + `oracle_display_list` → tests/support | skia −1.8k, web −0.2k | golden suites under `--features skia` in all 3 CI jobs; [INV:golden-artifacts-out-of-tree] docs updated | none |
| S2 | Scaffolding + discovery-based `BUILTIN_DIRECT_SPECS` + generic `nv_policy!` generator (absorbs image + linking constants) | ±0 | `codegen abi --check` byte-identical outputs; `scaffold_roundtrip` | touches `codegen.rs` (linking slice 5 is done) |
| S3 | **Landed.** X1 + X2 + X3 in `nativeview-engine::ext::input`, adopted by core controls C (key disposition, pointer norm) and portals (close request as DefaultAction #0); `nativeview-tv-web` migrates. Deviations, see §3.2a | web −0.1k, skia-shell +0.1k | existing close_request/key/pointer tests; tv CDP E2E; zero-alloc dispatch test (zero allocs, [INV:shortcut-zero-alloc-dispatch]) | **core controls C + portals.** Land as the API those rounds finish on; do not build a parallel path |
| S4 | **Landed** (see §3.2b). **X8 SceneFacts** (ABI v12; v11 went to the overlay anchor in `20a472eb6`; pulled forward into the portals round so Android/Compose/Flutter/Apple read `close_target` instead of porting `TopLayerPolicy`): `top_layer_states` → fact #1, + `close_target`, `backdrop_color`. All 5 readers generated | +ABI | `offset_of!`/`static_assert`, 6-language parity suites | **portals round** (ABI v10). Sequence right after its core lands, before host adoption |
| S5 | **Landed.** F1/F6 host adoption: all 9 native hosts read `close_target` / `topmost_modal` facts; Web uses native `CloseWatcher` / `closedby`; retired `close-request` family & `Slice::S5` | hosts −0.6k…−1k | per-host input parity suites; Android `-Xcheck:jni` | this *is* the portals BACKLOG item, done on S4 facts |
| S6 | **Landed.** **X4 FrameParticipant**: `nativeview_engine::ext::frame::{FrameClock, FrameWaker, FrameTickRegistry}` (bitmask idle check, wasm32-safe `step_at`, shared `MAX_DT_S` clamp); `FrameTickHook` stays in `runtime_app.rs` until a 2nd real production consumer lands alongside `MotionRuntimeTickHook`; `skia-shell` on `FrameClock`, `skia/frame_hook.rs` stays as Skia's `ExtensionInfra` paint-override adapter | skia −0.0k (adapter kept), runtime +bitmask | `ext::frame` + `motion` zero-alloc + `wasm32` check + `runtime_tick_idle_frame_hook` (42.2 ns) | core controls C (timer) |
| S7 | **X5 + X9 image**: `nativeview-resources` (state machine, worker, decoders), `nativeview-store::lru`, placement → `image_dest_rect` fact; hosts call the policy API and keep only decode/upload; Apple SwiftUI and apple-common share it through the C API (supersedes the BACKLOG "one Apple image cache" SwiftPM blocker, since no shared Swift source is needed) | skia −4.6k, hosts −2.5k…−3k | the `95f4707e9` deterministic tests move along; per-host waiter/deliver/fence contract vectors replay against the Rust impl; image_decode bench, no regression | recent image-cache rounds (settled) |
| S8 | X9 linking inbound C ABI; delete Swift/Dart/Java queue copies (keep Dart vectors only for Flutter web) | hosts −0.5k | contract vectors, TSan/ASan producer test | none |
| S9 | F7 `nativeview-engine::drag`; web + skia-shell adopt | web −0.4k, skia-shell −0.2k | drag tests, [INV:drag-drop-zero-idle-listeners] | none |
| S10 | **Landed.** X6 PaintLayer/DomOverlayLayer + `packages/modules/inspector/{skia,web}` | skia −0.9k, web −1.4k | inspector e2e, 8 B / 1 branch bench | none |
| S11 | **Landed.** `nativeview_layout::interaction` lifted (`interaction.rs` deleted from `skia`); `state_css` already shares `media_css::write_row_patch_view_decls` | skia −0.1k | `paragraph_hover_zero_alloc` + `nativeview-layout::interaction` tests | done |
| S12 | **Landed.** `nativeview-engine::editing` (`grapheme`, `bidi`, `focus`) lifted; `focus.rs`, `text_bidi.rs`, `text_grapheme.rs` deleted from `skia` | skia −0.4k | text_maturity / input_selection / placement | done |
| S13 | **Landed.** F8 `value_generation` scene fact (all 5 SceneReaders via `codegen abi`) + F9 `nativeview_abi::key_names` W3C vocabulary; `Slice::S13` retired | all 5 readers | `codegen abi --check`, `scene_facts_invariants`, `placement` | done |

Each slice lowers the LOC ceilings and removes its `Pending` and fingerprint baseline entries in the same commit.

---

## 6. Process

**AGENTS.md** additions, under Engineering Principles:

> **Logic placement, module path first** [INV:backend-submodule-allowlist] [INV:host-policy-single-source]: Backends hold only rendering and platform glue listed in the backend allowlist. New capability logic goes in a module leaf behind an extension point (`InputInterceptor`, `DefaultAction`, `PointerGeometry`, `FrameParticipant`, `ResourceLoader`, `PaintLayer`/`DomOverlayLayer`, `CascadeLayerSource`, `SceneFacts`, Direct-FFI). Platform-agnostic state machines go in `packages/core`. Hosts consume shared policy through scene facts, Direct-FFI or generated `nv_policy!` constants, never hand copies. Start with `nv new module` / `nv new scene-fact`. A missing extension point is a core change with ≥ 2 consumers, never a backend special case.

**Delegate-brief template line:**

> Placement: new capability logic → module leaf via extension point <X> (`nv new module …`); shared policy → core + scene fact / Direct-FFI / `nv_policy!`. Backend or host edits beyond rendering/glue need a `BACKEND_SUBMODULES` entry with justification; no hand-copied constants in hosts.

**Review lens 5, "Placement":** added to the 4-lens dual review. Questions:

- Does any new logic in `packages/backends/*` or `hosts/*` decide policy rather than render or bind?
- Is it duplicated in another language?
- Which extension point should it use?
- Did the allowlist, `POLICY_FAMILIES` baseline or LOC ceilings grow? Any growth needs an explicit justification in the PR body.

---

## 7. Risks and open questions

| # | Question | Tradeoff | Recommended default |
|---|---|---|---|
| Q1 | Image cache over FFI for SwiftUI immediate-mode `Canvas` (a lookup per image per frame) | Swift→C ~5 ns × N images per frame, vs 6 copies of the algorithm. JNI ~30 ns | **FFI.** Bench 500 images per frame in S7 and abort to "Rust owns the state machine, hosts get a per-frame resolved `image_handle` fact" only if it exceeds 0.1 ms |
| Q2 | Flutter web / pure-TS cannot FFI | Keep a Dart policy copy (vector-checked) vs drop Flutter web | **Keep**, named in `NO_FFI_TARGETS`, vector conformance mandatory |
| Q3 | Launch deep link before the runtime/app dylib loads (hot reload `dlopen`) | Rust queue in a host-linked staticlib vs host-side queue | Staticlib (`nativeview-linking` `cdylib`/`staticlib` leaf, process lifetime) |
| Q4 | Generic extension points risk a "god hook" | Flexibility vs indirection | ≥ 2 consumers at landing, enforced by [INV:extension-point-has-consumers] |
| Q5 | Editing state into core (S12) with only skia + skia-shell consumers | YAGNI vs one place for caret/IME logic | Move: the split between `focus.rs` and `text_edit.rs` is already a duplication smell. Headless tests become the 2nd consumer |
| Q6 | False positives in the constant detector | Noise vs coverage | Distinctive-value set + stem match; central exceptions with reasons; start in ratchet mode |
| Q7 | The ABI v11 SceneFacts table right after v10 | Two ABI bumps back to back vs living with `_reserved_ptr` hacks | Bump. Every later fact then needs no layout change |
| Q8 | Crate count and build time (+`nativeview-resources`, `nativeview-golden`, `nativeview-test-support`, inspector ×3) | about 1–3 s `cargo check` each | Accept. Leaves are feature-light; measure in `iteration-speed.md` |
| Q9 | Should skia-shell (20.9k) be in scope? | The biggest host-policy hub | Yes for F1/F4/F7/F8 via S5/S3/S9/S13. A full window-layer split is a separate ask |

---

### Decisions (user, approved)

- The plan is approved. Order: S0, then S1/S2, then the rest as listed in §5, starting after the current fix rounds land.
- **Q1:** hosts reach the image cache over FFI. The S7 bench (500 images per frame) gates this. If the generated bindings' FFI overhead or introspection is the problem, define our own thin FFI layer in the manner of Expo Modules 2.0's JNI layer (https://expo.dev/blog/expo-modules-2-0-new-jni-layer). Do not fall back to per-host copies.
- **Q7:** bump the ABI for the SceneFacts table. This is now v12, because `20a472eb6` used v11 for `anchor_node_id`, which stays a per-overlay record field rather than a per-node fact.

## 8. Prior art

- **Flutter engine:** the shared `PointerDataPacketConverter` normalises and synthesises pointer sequences once for all embedders. It drops non-finite positions ([flutter#194973](https://github.com/flutter/flutter/pull/194973)) and fixes synthetic button state ([engine#23111](https://github.com/flutter/engine/pull/23111)); see [pointer.dart](https://github.com/flutter/engine/blob/master_archived/lib/ui/pointer.dart). Embedders supply only raw events, so this is the X3/F4 model.
- **React Native Fabric:** the C++ `ImageRequest`/`ImageResponseObserverCoordinator` is shared, while `ImageManager` is per platform ([discussion #31](https://github.com/reactwg/react-native-new-architecture/discussions/31)). That is the X5/X9 split. Two warnings carry into S7's contract vectors: a retained-data leak ([#51198](https://github.com/facebook/react-native/issues/51198)) and synchronous replay that reorders events ([#58314](https://github.com/react/react-native/pull/58314)).
- **Chromium:** `DEPS` `include_rules` + `checkdeps` presubmit, and `//components` may use higher layers only through explicit DEPS ([dependencies.md](https://chromium.googlesource.com/chromium/src/+/main/docs/dependencies.md), [components/README](https://chromium.googlesource.com/chromium/src/+/main/components/README.md)). This is the allowlist-by-default model behind [INV:backend-submodule-allowlist].
- **Slint:** backends implement narrow `Platform`/`WindowAdapter`, and the `Renderer` trait is internal ([docs](https://docs.rs/slint/latest/slint/platform/trait.WindowAdapter.html)). This is the analogue of backends implementing only `TextGeometry`/`PointerGeometry`/decoders.
- **Servo/WebRender:** WebRender is a display-list renderer with no DOM policy ([webrender](https://github.com/servo/webrender)). This is the target shape for `nativeview-backend-skia`: display list → pixels + platform glue.

---

The LOC figures come from `git archive origin/main` with test files excluded. Treat the split points inside `image_cache/` and `key_events.rs` (~1,983/1,783 and ~250/250/140) and the per-slice Δ LOC as estimates. One finding is unconfirmed: I classed `interaction.rs` and `focus.rs` as engine primitives from their module docs, and S11/S12 should check that against the code first.