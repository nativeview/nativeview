# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full L0–L4 & clean-slate Tier 1–3 capability coverage lives in [docs/progress.json](./progress.json).

---

## P0 — `v0.1.0` External Registry Bootstrap & Tag Cut ([docs/design/release-pipeline.md](./design/release-pipeline.md) §12)

- [ ] **One-time external registry bootstrap & `v0.1.0-rc.1` → `v0.1.0` launch**: all code, manifests, packaging scripts, and `.github/workflows/release.yml` are landed on `main`; remaining manual org/registry setup steps before cutting `v0.1.0-rc.1`:
  - Create public repos `github.com/nativeview/homebrew-tap` and `github.com/nativeview/nativeview-swift`, configure GitHub App `nativeview-release-bot` (`RELEASE_BOT_APP_ID`, `RELEASE_BOT_PRIVATE_KEY`), and create the tag-protected `release` GitHub Environment.
  - Request temporary crates.io new-crate publish burst increase from `help@crates.io` for the 65 Wave 1 `nativeview-*` crates (at least 7 days before tagging).
  - Bootstrap `@nativeview` org on npmjs.com, `io.github.nativeview` namespace + 4096-bit RSA GPG key on Sonatype Central Portal (`MAVEN_CENTRAL_*`, `GPG_SIGNING_KEY`, `GPG_PASSPHRASE`), and verified `nativeview.dev` publisher on pub.dev.
  - Cut `v0.1.0-rc.1` to verify Stages 1–5 and idempotent re-runs across all 7 channels, transition crates.io / npm / pub.dev to tokenless OIDC Trusted Publishing and revoke bootstrap tokens, then push signed annotated tag `v0.1.0`.

---

## P0 — Green `main` (CI `./scripts/check-all.sh`)

- [ ] **arch-invariants guard runtime**: one full `run_repo_guards` pass over a repo overlay costs ~30–60 s under load; `module_scaffold_roundtrip` does ~7 of them (`test_changed` runs it only for scaffold / codegen / arch-invariants changes). Incremental guard runs (re-check only the overlaid files' guards) would make it cheap enough for every change.

## Ported from stale branches (unverified)

Ported by hand (no build / test run) from the deleted `t3/web-tv-dpad` (`b3e8d7100`), the NodeStore word-table branch (`b201252f6`) and `t3/standardize-hashing-xxh64` (`70a062638`); the NodeStore and XXH64 branches were already fully on `main`.

- [ ] **TV live probes** (deferred, need a live Chrome run): non-modal `show()` dialog trapped only by `aria-modal`, ARIA bottom-sheet trap, a foreign modal outside the surface keeping native keys, a page `preventDefault()` beating TV navigation, Select on a `<dialog>` never clicking it, 500 / 2,000-focusable collect + move timing, and the re-entrancy probe asserting the handler saw Select and Back.
- [ ] **Native `<input type=radio>` / `type=range` arrow ownership** (deferred, needs design): the branch made radios own both axes and `range` non-text-like. On `main` that would make `should_prevent_default_widget_key` `preventDefault()` native radio / range arrows whenever the app has a keydown listener. Decide whether native controls get ownership for TV without widget `preventDefault()` (e.g. a separate "TV-owned" axis set).

## Ported from old local branches (unverified)

21 local-only `t3/*` branches (4–12 days old) were classified change by change and deleted locally; each stays on `origin/backup/t3/<name>`. 18 had every unique commit already on `main` under another SHA (squash / rebase landings) or were obsolete (Dioxus / `rsx!`, legacy-prefix crates, the legacy C++ Fabric bridge). Only `t3/ux-phase0-unified-theme-studio-state` `f9d862a66` (Pass-2 review findings) had live, missing work; the rest of that commit is deferred below.

- [ ] **Verify the ux-phase0 Pass-2 port**: `cargo test -p nativeview-ui --test theme_audit` (the indicator audit now judges a control against its *parent's* background, so the existing showcase test may surface new violations), `cargo test -p nativeview-arch-invariants` (theme hygiene unit tests + the repo guard with `packages/tools/cli/src/docs` added), `cargo test -p nativeview-studio-workspace` (forged NWS snapshot versions), `cargo clippy -p nativeview-kitchen-sink --all-targets -- -D warnings` (new `deny(unwrap_used, expect_used)`), docs-site SSR first paint in all 4 appearances, `run.mjs` with and without `NV_E2E_ALLOW_FALLBACK=1`.
- [ ] **`aria-current`** (deferred, ABI): needs an `AriaCurrent` word enum + `Accessibility.current` column, emitted by every leaf (web SSR + DOM `aria.rs`, AccessKit, Apple, Android, GTK/Qt/Windows, Flutter) and the docs sidebar switched from `aria_selected` to `aria_current = "page"` on links.
- [ ] **`solid_sinks`** (deferred): the branch's syn visitor judged each `Tone::solid` read by its real sink (field init, let, assign, method / fn name, the CSS declaration a `format!` placeholder lands in). Its `rsx!` key scan must become a `view!` token scan before it can replace the 3-line `solid_is_fill` heuristic in `arch-invariants/src/hygiene/theme.rs`.
- [ ] **Theme hygiene, remaining bypasses** (deferred, design): flag hand-built `Rgba::rgb(` / `ColorRgba { .. }` values (today ~40 hits: `nativeview-docs-site` `bin/.../readme_svgs.rs` GitHub palettes and `build.rs` hero glows need an exemption or theme tokens first); skip `#[cfg(test)]` ranges; join multi-line statements and ignore case in the tree-scrape check.
- [ ] **Docs / Studio UI follow-ups** (deferred, need live UI checks): themed focus ring + hero glow in the docs head chrome keyed on `data-nv-appearance` (needs the client to keep that attribute current after hydration); docs theme-mode control and Studio `OptionRow` as `role=button` + `aria-pressed` toggles in a `role=group` (radios without roving tabindex); `ThemeModeCell` owned by `DocsAppState`; island boot errors surfaced (`Islands unavailable: …`); O(1) `MetricsDomain`; `ssr_variants` round-trip check (base + overrides == variant); landing CTA transparent border; calendar `muted` contrast row; `deny(unwrap_used, expect_used)` for `fullstack-issues/client` once `browser.rs`'s boot-config `expect` is gone.
- [ ] **wasm-size research prototypes** (not adopted): `hosts/web-raw` (raw 0-import ABI + `nv_dom.js`), `hosts/web-min` (counter floor shell), the `nv_dom.js` CommandBuffer interpreter with its `WebDomMirror` parity suite, and the stage-6 fine-grained kernel / template compiler stay on their backup refs (cited in [research/wasm-size/README.md](./research/wasm-size/README.md)). Re-port only if stage 3 (JS interpreter) or template extraction is scheduled.

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [progress.json](./progress.json))

- [ ] **Declarative haptics S7 follow-ups ([docs/design/declarative-haptics.md](./design/declarative-haptics.md))**: S0–S6 shipped (`nv.haptic` 1-word 4-trigger table, X1 interceptors, `NodeHapticExt` / `view!` props, `HapticsSpec::{interaction, prepare}`, Apple singleton generator cache, Android `View.performHapticFeedback` + Compose `HapticFeedbackType`, Web `WebTableCaps::DECORATION` + `HapticWebSystem` iOS switch overlay + PWM `nv_policy!`, `Switch` C1, Windows `SimpleHapticsController`, Flutter/Dart). Remaining future items: CSS Haptics `resolve_style` emitter behind `CSS.supports` once a browser ships it, and scroll-snap firing on `HapticTrigger::Snap` once core scroll-snap events exist.

- [ ] **Pluggable & Composable Engine Seams ([docs/design/pluggable-engines.md](./design/pluggable-engines.md))**: execute the remaining 5-tier zero-overhead pluggability roadmap (Ranks 1–4 landed: `nativeview-physics` + `ScrollPhysicsEngine` + `packages/modules/scroll-physics`; unified `FocusTraversalPolicy` + `SpatialFocusPolicy` + `focus_traverse`; `SurfaceRuntime` `InputChain` + `dispatch_events_ex` + `shortcuts`/`tv` runtime adapters; unified `FrameTickRegistry` + `FrameWaker` + `tick_ex` + pluggable `VsyncPacer` & all-platform host pacing; unified `MemoryPressureHub` + `notify_memory_pressure` + `AssetSource` / `ResourceDecoder` / `AsyncResourceState` / `ResourceWorkerPool`):
  - **Rank 5** (P5a + P5b landed: `PointerTable` + W3C capture, core-routed `RAW_POINTER` samples, `NvGestureSettings` / `GESTURE_POLICY`, `GestureArbitrator` deleted; core gesture arena `CoreRecognizer{Tap, CapturePan, ScrollDrag, ContextMenu}` + touch scroll handoff + `touch_action`; Flutter canvas / SwiftUI canvas / Win32 / Qt Quick / skia-desktop on raw samples; spec §7):
    - **P5b leftovers**: Android `ChartCanvasView.java` tap slop → raw samples; the Dart (`OverlaySlab.pressOutcome`, `NvSceneTree.topLayerPress`) top-layer port lost its last production consumer with the Flutter canvas: delete it with its [INV:top-layer-policy-conformance] Dart vectors unless a Flutter native-widget host needs it; host suites for the migrated hosts (Win32 runtime on Windows, RNW `NvRnwComponentView` raw forwarding) still need a Windows run; right-click / Menu / Shift+F10 `ContextMenu` synthesis; velocity uses dispatch time (SwiftUI `Date()`, C++ `EventFactory::now_us()`) instead of OS event timestamps; remaining low-priority polish (dead arena `eager`/sweep-on-up paths, tick-fired event timestamps, macOS 15 `SpatialEventGesture` right/middle mouse, Qt/SwiftUI OS gesture settings reporting, test-only `hitTest` leftovers, Flutter `_panZoom` / Qt `wheel()` scroll-chain deduplication, `touch_scroll_drag_64` bench assertion, multi-finger lift during touch scroll, `scroll_chain_can_consume` bounce overflow check).
    - **P5c**: native-widget hosts (AppKit / UIKit / GTK / Qt Widgets / Android views), `on_pan`, `on_context_menu` consumers, W3C click count (`detail`) on `Press` for text-input multi-click (the arena keeps no double-tap timer: no consumer holds the arena).
    - TS / Swift ingress validators lack `NvPointerExt` validation parity with Rust (Dart / C++ / Java encode only).
  - **Rank 6**: Wire `LeafMeasureHook`, `DragPayloadContributor`, `LeafHitTestHook`, and multi-extension `TypedStyle::extension`.
  - **Rank 7**: `FontSource` / `TextMeasurer` baseline+caret extension + Skia-free `nativeview-compositor` (`CompositorScene` + `ReplaySink`).

- [ ] **Examples + Runnable Example Apps for Every Module Across Every Platform**
  - Every capability module under `packages/modules/*` MUST ship colocated runnable examples and platform-native example apps (`packages/modules/<cap>/example/`) covering every platform it supports (Web/WASM, Desktop Skia/macOS/Windows/Linux, iOS Simulator `.app`/`.appex`, Android Emulator APK, Windows 11, Flutter/RN where applicable) so anyone can test each module end-to-end on real OS runtimes.
  - **First reference app (`packages/modules/widgets/example/`)**: shared `view!` widget provider (`todos`, `focus`, `status` exercising `widgets`, `gauge`, `progress`, `date-text`, `toggle`, `svg`) with runnable iOS Simulator `.app` + WidgetKit `.appex`, Android Emulator zero-AndroidX APK (`arm64-v8a` JNI + `NvAppWidgetProvider`), and Windows 11 Adaptive Cards 1.5 / MSIX `IWidgetProvider`.
  - **Remaining modules needing dedicated per-platform example apps or live host-app showcase screens**: `svg`, `canvas`, `blur`, `motion`, `tv` (Android TV / tvOS / Tizen / webOS), `desktop-menu` (macOS / Windows / Linux GTK4+Qt6+Skia), `filesystem`, `clipboard`, `linking`, `secure-store`, `system-env`, `haptics`, `storage`, `accessibility`, `video`, `webview`, and `camera` (when L4 standalone camera lands).

- [ ] **Landed without gates (2026-11-29): verify, review, finish**. At the user's request the top-layer round-2 host commits (`feaa68e7f`…`3e2fd0d53`: Apple/AppKit/UIKit + SwiftUI on the shared policy, `anchor_node_id` exclusion, one overlay focus outcome for every native host, per-language `OverlaySlab`, WIP Flutter adoption) landed with **no builds or tests**.
  - **Verify first**: workspace `cargo check --all-targets`, `cargo clippy --workspace --all-targets -D warnings`, `codegen abi --check` (last green on `c3773fc1e`), macOS shell CMake + ctests, iOS suite, every host-cxx consumer (GTK, Qt Widgets/Quick, Windows on `samuel-pc`), host-swift / swiftui-kit, Flutter, then the Web E2E.
  - **Pending fresh-eyes reviews**: top-layer R3 (the commits above), Core Controls C R2 (`6b76f52b3`, `9ea6afb1e`), `@container` R4 (`b6b008be5`).
- [ ] **Top-layer R2 review leftovers (verify which the landed commits closed)**: `same_overlay` must compare `anchor_node_id` (+ `static_assert(sizeof(NvOverlayItem) == 32)`); Qt Quick `step_tab` allocates and sorts a vector per recursion level per Tab; host tests for a removed opener, nested modals and a popover inside a modal.
- [ ] **`[INV:max-650-lines]` for every language**: `check_production_file_sizes` (`arch-invariants/src/hygiene.rs`) only counts `.rs`. Extend it to `.mm/.m/.h/.hpp/.cpp/.c/.swift/.kt/.java/.dart/.ts/.tsx/.mjs/.js` (same test / bench / `.generated.` exemptions) and split the non-Rust production files still over the cap, among them the GTK / Qt reconcilers and `hosts/web-shell/e2e/run.mjs` (~3.2k).
- [ ] **Backend slimming (approved plan)**: execute remaining follow-ups of [docs/design/backend-slimming.md](./design/backend-slimming.md) (S2–S6, S7a, and Modular Hosts + Q1=C Closure M0–M6-4b landed: all 13/13 backends extracted and module-free, all 7 optional capability tables extracted into standalone modules, 14 universal core tables locked by `[INV:core-tables-minimal-box-set]`) on the S0 placement guards (`arch-invariants/src/placement/`).
  - Guards not in S0 because they have nothing to check yet: `NO_FFI_TARGETS` (S8, Flutter web Dart copy).
  - **`focusable` fact cost**: `fill_focusable` (runtime `scene_facts.rs`) is skipped when neither the store nor a cascade input changed (`DeriveInputs`, `5764b9cab`), but every frame whose store commit changed anything still rewrites all `node_capacity` slots (an O(depth) ancestor check per self-focusable node). Once a large-tree bench (10k+ nodes, few changes per frame) shows it in `publish_us`, re-derive only the dirty / moved slots and the subtrees whose `Interaction`, `Overlay` or cascaded `display` changed, like `box_kinds`' targeted re-resolution.
  - `nv_policy!` follow-ups: `packages/modules/image/flutter` (`NvSceneImageCache`) does not yet read generated `IMAGE_CACHE_POLICY` constants (not a listed consumer yet, S7); close-request keys stay in the scene-fact readers (string vocabulary with `isCloseRequestKey`, guarded by `close_request_guard`), not `nv_policy!` (integer families only).
- [ ] **Tooling: `kache` compiler wrapper** (global `~/.cargo/config.toml` `rustc-wrapper`) stalled one proc-macro compile for 29 min and moved `target/*/incremental` directories mid-build, failing many crates. Agents currently verify with `RUSTC_WRAPPER= CARGO_INCREMENTAL=0`. Root-cause or scope the wrapper so cache hits never mutate a live target dir.

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnv_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **`nv.svg` native follow-ups ([INV:svg-native-every-host] landed)**
  - `mirror_directional`: native hosts receive no resolved per-node layout direction (`Layout.direction` is inherited and unresolved in the scene ABI); publish the resolved direction, then mirror pictures under RTL in the shared drivers (Web mirrors via CSS `[dir=rtl]`, Skia mirrors unconditionally).
  - Run the Direct2D `nv.svg` pixel suite (`d2d_svg.cpp`) live on Windows (`samuel-pc`).
  - **Generate the paint flags and their validation**: `PAINT_*` / `PAINT_*_CURRENT_COLOR` bits and `resolve_paint` are hand-copied into C++, Swift, Java and Dart, and only Rust `validate` rejects a `currentColor` flag without its paint or a non-zero `rgb` in a `currentColor` word. Describe the flag bits (named bits + "requires" relation) in `SVG_PICTURE_CODEC_DESC` so `codegen abi` emits constants and checks per host; move the rounding vectors into the shared fixture.
  - **Untinted `currentColor` = inherited text color**: untinted it is opaque black today; CSS gives it the inherited `color`. Needs the resolved text color as a host-scene fact (Skia's `PluginCanvas::inherited_text_color` is already there but unused by `SvgSkiaSystem`); on web set `color` on the `<svg>` and emit `fill="currentColor"` so a tint change restyles instead of re-serializing.
  - **Tint-invariant pictures**: a picture with no `currentColor` paint renders identically under any tint, yet Skia caches one picture per `(content_hash, tint)` and Windows / Qt / GTK / Apple redraw on every tint change. Record "has currentColor" once at validation and drop the tint from cache keys and redraw checks when clear.
  - **Static baked pictures**: `svg_picture!` decodes its words into an owned `SvgPicture` (an `Arc` per shape, hashed in `from_words`, `new`, and again on `intern`). Let `SvgPicture` borrow validated `&'static [u32]` words so baked icons intern without decode or rehash.
  - Rename C++ `svg::Paint` (a shape's resolved fill + stroke + width) to `ShapePaint`: Rust `nativeview_svg::Paint` is one paint source.

- [ ] **Skia renderer: promote hot plugin pictures to GPU textures only if replay is the bottleneck ([INV:plugins-native-skia])**
  - The picture cache is verified and finished (see CHANGELOG); `skia_plugins` shows warm SVG complex 1024 / canvas stress5k 1024 frames dominated by picture replay. Cache a texture per hot node only if a GPU (`skia-metal`) profile confirms replay, not upload or layout, dominates.

- [ ] **Direct-First Hybrid FFI, Generic `ByteTransport`, Lock-Free `ServiceSlots` & Host-Service Decoupling (Windows MSVC Verification; Phases 1–5 landed)**
  - **Live Windows MSVC verification**: run live MSVC `/W4 /WX` verification of `packages/modules/*/windows` + `hosts/windows-shell` on `samuel-pc`.

- [ ] **Track 3B — Native Host Linkage, Hardware Vulkan/D3D12 Verification & OS Parity (Post-Track 1B-2)**
  - Run live MSVC `/W4 /WX` & native Win32 keyboard/IME/UIA (`nativeview_accessibility_windows.dll`) verification on Windows (`samuel-pc`; implementation + portable/zero-alloc tests landed in `75d4dbb1`), bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnv_runtime` (zero throwaway C++/JNI/Swift rewrites), and run real hardware Vulkan/D3D12 Skia parity tests on Linux/Windows GPUs (`samuel-pc`).

- [ ] **TV, Watch & Spatial Platform Backends — On-Device TV & Android TV Host Follow-Ups (`f08be669` landed)**
  - Engine (`nativeview-tv`), backend key interceptor, `nativeview-tv-web` controller, Kitchen Sink `?tv=1` / `#nv-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, and Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad.mjs`) are landed; remaining: physical on-device Tizen/webOS hardware validation and Android TV host forwarding of Back (consumed by the Activity).

---

- [ ] **Host conformance single spec ([docs/design/host-conformance.md](./design/host-conformance.md), [INV:host-conformance-single-source])**: spec crate, C++/Java codegen, and live 10/10 0-skip runners for `skia-shell`, macOS AppKit, GTK4, and Qt 6 Widgets landed (`PENDING_RUNNER_CEILING = 3`). Remaining:
  - Runners for Windows (implement the a11y probe through `IUIAutomation` in the test target, not a skip), Android JVM (hit / a11y / pixel need a real `View` hierarchy: Robolectric or an instrumented path, not a skip), and Web (CDP probe in `web-e2e`).
  - Grow the spec family by family (top layer, scroll, components paint, desktop-menu dump, Direct-FFI module calls) and delete each host's hand-written duplicates, mapping every deleted assertion in the design doc's §6.

## P1 — Verify on `samuel-pc`: `85dadd4bb`, `e94aeea86` (merged unbuilt from `t3/widgets-windows-verify` + `t3/windows-msvc-fixes`)

- [ ] **MSVC `/W4 /WX` build**: `packages/modules/widgets/example/windows` (WIN32 subsystem + `/ENTRY:mainCRTStartup`, `/bigobj`, `attach_parent_console_if_needed`), `packages/modules/widgets/windows` + `packages/modules/toggle/windows` (+ their `test_adaptive_card_emitter` / `test_toggle_adaptive_card`), `packages/backends/windows` + `hosts/windows-shell` (new `nv/host/scrollbar.hpp`, `NvWinHost::scrollbar_*`). Fix any warning at the root.
- [ ] **Widgets Board render** (`build.ps1`, packaged with the VCLibs / WindowsAppRuntime 1.8 dependencies): no console window on COM activation; `--preview` prints to the parent console; text buttons are native `Action.Execute` (accent → `positive`, attention → `destructive`); checked toggles `emphasis` + green `good` checkmark in light and dark mode; `container_relative_shape` roots without double border / rounded corners; SpaceAround/SpaceEvenly/Center gauge rows evenly spread. The emitter changes (`has_border` no longer blocks the native button path, toggles no longer `accent`) may break existing `test_adaptive_card_emitter` expectations: update them to the new output.
- [ ] **windows-shell scroll tests**: `nv_windows_shell_test` (`test_scroll_containers`, new `test_scrollbar_thumbs`) and the D2D suite (new `test_scrollbar_thumb_pixels`); live: drag a thumb, click a track, release outside the window, Alt+Tab mid-drag (capture loss ends it).
- [ ] **Core + gate**: `cargo test -p nativeview-layout -p nativeview-runtime` (`scroll::scrollbar_thumbs`, `scrollbar_c_api`), clippy, `cargo xtask codegen abi --check`, arch-invariants LOC ratchet (`packages/backends/windows` 4 195, `packages/core/host-cxx` 9 864 raised by the measured delta; re-measure, P5a grew `owned_events.hpp` meanwhile).
- [ ] **Follow-ups**: Skia backend paints the same thumbs but has no thumb drag and ignores `Scrollbars::Never`: move press/drag/track-jump into the core pointer stage (one implementation for Skia + Windows, then delete `NvWinHost::scrollbar_*`); touch/pen thumb drag on Windows (`WM_POINTER` path) is not wired.

## P1 — UI & OS Capability Maturity (from [progress.json](./progress.json))

- [ ] **`packages/modules/gpu-canvas`: instanced MSDF / SDF text & label atlas pass**
  - Retained instanced circles, rounded rectangles, quadratic Bézier edges, O(1) `Camera2D` uniform, CSR `SpatialGrid2D` picking/culling, `LodPolicy`, and optional `graph-layout` one-pass upload bridge are landed; next step is adding a single-pass instanced MSDF/SDF glyph-atlas pipeline gated on `LodPolicy::show_labels(zoom)` for crisp 60–120 fps zoomed labels across 10k+ nodes.

- [ ] **`nv.native_component` runtime verification on unrun hosts**
  - Run the native-component leaves end to end where this Mac could not: iOS Simulator (UIKit path compiled only), Android Views / Compose on an emulator, Windows (mingw-compiled only: `WinNativeChildHook` HWND placement, `STATIC` placeholder, `DestroyWindow` on unmount), GTK4 / Qt live hosts with a registered factory.
  - Add a dogfood example that imports a real RN component (`nv codegen import-rn`) and registers a factory on each host.

- [ ] **Close-Request Host Follow-Ups ([INV:close-request-single-path] landed across all 9 native hosts + Web)**
  - Focus in SwiftUI, UIKit and Flutter: SwiftUI tracks focus only from its native text inputs' `focus` / `blur` (other controls never take focus; inert content is unmounted, no Tab trap / opener restore), UIKit restores only focused text inputs and has no hardware-keyboard Tab trap, and Flutter moves focus only on a primary press (`PressFocus.pressFocusTarget`): no Tab traversal, modal trap or opener restore when an overlay closes.
  - Win32 / Direct2D top-layer paths (`Overlay.cpp` focus, D2D scrim) are tested only through the portable core on macOS: run `nv_windows_shell_test` on `samuel-pc`.
  - Native `nv pair` client: the pair server never routes close requests (the paired host owns the scene; the Web client's browser close watchers close natively). A future native pair client needs a wire message carrying the app's `DispatchResult::CLOSE_REQUEST` for the dispatched `EventBatch`, routed client-side through `LaidOutScene::dispatch_routing_close_request`.

- [ ] **Post-Dioxus-removal (M5) follow-ups**
  - Re-record `benchmarks/baseline.json` with `cargo xtask bench record` so the `reactive_view/*` suite (`initial_frame_render`, `incremental_state_update_diff`, `tier1_hot_patch_apply`) replaces the deleted `dioxus/*` metrics; the docs-site hot-path chart reads `rust::reactive_view/incremental_state_update_diff`.

- [ ] **Tier-1 Core Controls Follow-Ups**
  - C ABI apps (`CAbiAppAdapter`, `nv_export_app!`) expose no async poll entry, so `NvApp::poll_work` tasks (timers, fetches) of dylib-loaded apps never run; in-process `NvAppAdapter` / `ReactiveRuntimeApp` and the Web shell poll them through the runtime `WakeBridge`. Add an `NvSurfaceApi` poll slot + wake callback.

- [ ] **Desktop OS Polish Follow-Ups (Live Windows MSVC & Linux Wayland Verification, Win32 Acrylic/Mica Backdrop, Frameless Titlebar Drag / Snap Layouts)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), `packages/modules/desktop-menu` v2 (incl. pure-GIO Linux `com.canonical.dbusmenu`, multi-DPI `icon_frames`, screen-space `TrayAnchorRect`, split left/right clicks, Win32 `NOTIFYICON_VERSION_4` + `TaskbarCreated`), and multi-surface `packages/modules/app-scene` (ADR-015, Slices 0–5) are landed; remaining work is live Windows MSVC `/W4 /WX` verification of `app-scene`/`desktop-menu` v2 on `samuel-pc` (MinGW-w64 `-Werror` 62/62 verified), live Linux desktop/Wayland `gtk4-layer-shell` runtime verification, optional Win32 `IDCompositionDevice` premultiplied Acrylic/Mica backdrop in `NvWinHostWindow`, and custom frameless titlebar drag / Windows 11 Snap Layouts.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `hosts/skia-shell` has inbound OS deep-link delivery on macOS (opt-in `kAEGetURL` hook via `NativeLinking::install_macos_get_url_guard`), but Windows and Linux `skia-shell` still lack inbound OS deep-link hooks; live Win32, Linux GIO, and Android APK linking paths are not run on macOS (desktop JNI + Robolectric + MinGW/C11 cross-checks only).

- [ ] **CSS `@container` Query Follow-Ups (size queries landed)**
  - Named containers (`container-name`, `@container <name> (...)`) and container-relative units (`cqw`/`cqh`/`cqi`/`cqb`).
  - Native OS-widget hosts (UIKit/AppKit/Android Views/GTK/Qt/Compose) read `nv.visual` rows straight from the zero-copy published table slabs, so `@media` / `@container` / state visual overrides never reach them (layout rects already do). Publish resolved responsive overrides once per frame in the scene export (a sparse override table in `NvSceneView`, runtime ABI bump + all five `SceneReader`s), then guard host parity.
  - The opt-in Yoga engine evaluates neither `@media` nor `@container` (debug builds warn once per engine).
  - Scene base-row style bypasses (audited by the `[INV:single-style-cascade]` ratchet): Skia box shadows (`oracle_display_list.rs`, `retained/emit.rs`, `paragraph_arena.rs`), paragraph content insets (`hit_test_helpers::paragraph_content_insets`), unanchored overlay insets (`overlay_scene.rs`), `scroll_axes_allow` overflow, and Skia text-input padding (`text_input.rs`) read base `Layout` / `Visual` rows, so an `@media` / `@container` / state patch of those properties is ignored there. Route each through `StyleCascade` and lower the ratchet.
  - Taffy-internal base-`display` reads outside the responsive gate: `transform_cb.rs` containing-block walk and inline paragraph compile (`paragraph/compile.rs`, honors `show_on` but not an `@media` / `@container` `display` on an inline span).
  - Writing modes: `ContainerEnv` treats inline-size as width; it needs logical axes once NV gains vertical writing modes.

- [ ] **Real-Yoga CI Coverage for `nativeview-layout-yoga`**
  - Without `RN_REACT_COMMON_DIR` every Yoga test skips and `cfg(nv_has_rn_yoga)` sources are never compiled, which hid a `c_api/shim.cpp` use-before-declaration build break (fixed with Slice B). Against RN `main` `ReactCommon/yoga`, 3 tests also fail on `origin/main`: `measure_root` min-width/aspect-ratio (got 300x150, want 120x60), `paragraph_yoga_tests` inline counter width growth, and `parity_units` `font_size 0` zero-height. Pin an RN Yoga revision, fetch it in `check-all.sh`, set `NV_REQUIRE_YOGA=1`, and root-cause those 3.

- [ ] **Deferred OS Capability Modules (Deleted Pure-L0 Stubs)**
  - The 7 pure-L0 stub crates (`audio`, `fonts`, `location`, `notifications`, `sensors`, `share`, `web-auth`) were deleted in Step 1 Part B because they had zero real OS implementations. Re-introduce each module only when backed by real OS APIs (CoreAudio/WASAPI/AAudio, CoreText/DirectWrite/Fontconfig, CoreLocation/FusedLocation, UNUserNotificationCenter/WinRT Toast/NotificationManagerCompat, CoreMotion/SensorManager, UIActivityViewController/Android ShareSheet, ASWebAuthenticationSession/CustomTabs) and verified on real targets.

- [ ] **Native `WebView` & `VideoPlayer` Adapters for Windows / GTK / Qt / Flutter**
  - Apple `packages/modules/{blur,webview,video}/apple` ships real `NSVisualEffectView`/`WKWebView`/`AVPlayer`, Windows ships real DWM blur, and Flutter ships real `BackdropFilter`. Counter-only `nullptr` WebView/VideoPlayer stubs and self-blur hacks were removed from Windows/GTK/Qt/Flutter; implement real WebView2/MediaFoundation, WebKitGTK/GStreamer, QtWebEngine/QtMultimedia, and platform-view adapters when needed.

- [ ] **Foreign Framework `<Island>` Compositor Runtime**
  - Spec-only `packages/core/interop/src/handoff.rs` was deleted in Step 1 Part B because zero runtime mounting existed. Design and build real native view-hierarchy and GPU texture handoff (`IOSurface`/`AHardwareBuffer`/`DXGI`/`DMA-BUF`) only when an end-to-end host compositor requires it.

---

## Postponed / Long-Horizon

- [ ] **Cross-Platform Camera — Live Hardware QA & Post-Slice-5 Follow-Ups (Slices 0–5 Implementation Landed)**
  - Plan: [docs/design/camera.md](./design/camera.md). Slices 0–5 implementation (consolidated L4 `camera.nv.rs` spec + `CAMERA_POLICY`, Skia Metal `P010`/D3D12/Vulkan external-texture importers & CPU `P010`/`Yuv420_888` decode, Apple/Web L4, Android CameraX `1.5.3` + `-Xcheck:jni`, pure-Dart `camera/dart` + Flutter `TextureLayer`/`camera/flutter`, Windows MF/D3D11 pure-C11 core, and Linux PipeWire/Portal/V4L2 pure-C11 core) is landed (see [CHANGELOG.md](./CHANGELOG.md)).
  - **Windows hardware & MSVC QA (`samuel-pc`)**: run live MSVC `/W4 /WX` build + D3D12 shared NT handle importer + real webcam capture/recording/3A/disk-full QA for `packages/modules/camera/windows` and `hosts/windows-shell` (`-DNV_ENABLE_CAMERA=ON`).
  - **Native Linux CI & hardware QA**: run live PipeWire (`org.freedesktop.portal.Camera` + `SPA_DATA_DmaBuf` modifier negotiation) and V4L2 (`VIDIOC_EXPBUF`) CI + real webcam QA with Vulkan DMA-BUF import across `skia-shell`, `gtk-shell`, and `qt-shell`.
  - **Physical mobile device QA**: run on-device camera matrix across physical iOS (ProRAW/HDR10 `P010`/HEVC Main10/multi-cam/thermal/interruption) and physical Android devices spanning `LEGACY`, `LIMITED`, `FULL`, and `LEVEL_3` hardware levels (CameraX `1.5.3`, `AHardwareBuffer`→Vulkan, Flutter `SurfaceProducer`).
  - **Preview geometry / orientation follow-up (optional)**: add a `stream_config_changed` event (or `RotationCoordinator` surface-geometry notification) if dynamic sensor/preview aspect-ratio and rotation transitions need push updates to host preview surfaces beyond current layout/table state.

- [ ] **Cross-Platform `<ShaderView>` / Portable Shader Effects (`packages/modules/shader`)**
  - Standalone opt-in module for custom GPU fragment/effect shaders (typed uniform buffers via `FlatResource`, zero core/backend coupling), lowering one portable shader authoring/IR subset to each host's native consumer: SkSL (`SkRuntimeEffect` on Skia, `RuntimeShader`/AGSL on Android 13+), WGSL/GLSL ES 3.00 (WebGPU/WebGL2 on Web), MSL/Metal AIR (Apple / SwiftUI `[[stitchable]]` / `CAMetalLayer`), SPIR-V/GLSL (Flutter Impeller, Qt 6 `qsb`, GTK4), and DXBC/D3D12 interop (Windows).
  - **Build-time path (default candidate)**: pure-Rust `naga` (already `wasm32`-clean with WGSL, GLSL ES 3.00, SPIR-V, MSL, HLSL) plus a small SkSL/AGSL backend for `nv codegen` / proc-macro emission, paired with Skia's persistent pipeline cache (`fPersistentCache`) or Graphite precompile.
  - **Runtime / SDUI / Studio node-graph path (watch list)**: re-evaluate [Shokado](https://shokado.org/) (zero-dep MIT C structured-SSA IR, untrusted-input sandbox, runtime linking, CPU VM for headless tests, direct SPIR-V/AIR/DXIL without LLVM/DXC) if we add wire-delivered SDUI shaders or a Studio visual shader graph — would require WGSL, GLSL ES 3.00, SkSL/AGSL, and broader DXIL/Metal coverage (either upstreamed or contributed).

- [ ] **Native Enriched Markdown Renderer & Rich-Text Input (`enriched-markdown` Bar)**
  - Reference benchmark: [software-mansion/enriched-markdown](https://github.com/software-mansion/enriched-markdown) (MIT, native text rendering & rich-text editing with Markdown output, zero WebViews). NV already has pure-Rust GFM/MDX parsing and a 13-language keyword highlighter in `nativeview-mdx`, docs-oriented renderers in `nativeview-docs`, and engine-level inline rich-text paragraphs (`NvParagraphSpan`) + native selectable text; this covers promoting and extending them into first-class reusable app primitives (standalone opt-in module / `nativeview-ui` surface, zero core/backend coupling).
  - **Read-only `<MarkdownView>`**: full CommonMark + GFM (tables, task lists, strikethrough, link pills, custom long-press/context menus, custom block renderers embedded inside native body text), **real-time LLM/AI streaming** (incremental block/inline parsing without full re-parse/relayout churn), RTL, Dynamic Type, and semantic HTML / VoiceOver / TalkBack / UIA / AT-SPI accessibility.
  - **Rich-text `<MarkdownInput>`**: live-styled native text editor (headings, lists, inline formatting, links, mentions) outputting clean Markdown, built on NV's native text-input / IME / UAX #29 selection primitives instead of a WebView.
  - **Opt-in heavy add-ons** (separate feature/crates so apps not using them pay zero binary size): block & inline **LaTeX math** (e.g., [RaTeX](https://ratex.lites.dev/) or native math layout with spoken-text screen-reader labels) and **tree-sitter** AST/semantic syntax highlighting for fenced code blocks (beyond the lightweight lexical highlighter below).

- [ ] **Lightweight Lexical Syntax Highlighting (`limn-hl` Candidate, Replacing `nativeview-mdx`'s Hand-Rolled Scanner)**
  - Evaluate [ekesti/limn](https://github.com/ekesti/limn) (`limn-hl` crate, MIT): pure-Rust, zero runtime dependencies, bytecode-driven grammars with selective `lang-*` Cargo features, offline language detection, and zero-copy `each_token` streaming (~190–330 MB/s in Rust; identical tokens across Rust/JS/TS/Go/Zig/C99).
  - Default lightweight highlighting tier for `nativeview-mdx` / `nativeview-docs` (replacing the hand-rolled 13-language scanner in `packages/framework/mdx/src/highlight*.rs`), `<MarkdownView>` fenced code blocks, and Studio code viewers where `wasm32` binary size and synchronous streaming speed matter; reserve opt-in `tree-sitter` for AST/semantic highlighting.

- [ ] **Layout Specialization & AOT Style Packing — Tier 2 (`TaffyStoreLayout` Fast Paths & `PackedStyle`, Profile-Gated; Tier 1 `StyleView`/containment/`changed_rects`/Skia+Runtime O(changed) resync landed)**
  - Gate on real profiles showing Taffy box math or `view!` style authoring (not text shaping or GPU rasterization) as the next bottleneck.
  - **Monomorphic `SIMPLE_FLEX_1D` kernel (or Taffy scratch arena)**: reuse spare bits of `NodeStyleFlags(u8)` to tag non-wrapping 1D flex containers (~85–95% of real NV containers: 0% Grid/`order`/`aspect-ratio`/`baseline`) for a 0-alloc stack-first single pass with exact Taffy fallback + `proptest` ULP parity fuzzing (or patch Taffy 0.16 with a caller-owned scratch arena to remove its ~2 allocs/node `Vec<FlexItem>`/`Vec<FlexLine>` churn).
  - **AOT `const` `PackedStyle` + `Theme`-cached `Rc` presets**: `const fn` builder emitting `&'static [u32]` `RowPatch` words (`IntoAttributeValue` with zero `Rc` alloc, O(1) `ptr_eq` skip, single `apply_row_patch`), paired with `Theme`-cached presets for `nativeview-ui` (where ~26% of styles are theme-token-only vs ~40–48% pure literals in apps).
  - **Virtualization & niche SIMD kernels**: list/grid virtualization so offscreen rows skip layout entirely; avoid general per-component machine-code AOT layout (49% of UI nodes are dynamic text leaves, L1i thrashing, breaks Tier-1 `RowPatch` hot reload & `NV02`/`cdylib` ABI).

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nativeview-rpc-wire` `89a67c3f` & Slice 2B `nativeview-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nv::service]` / `#[nv::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nativeview-ui`, `nativeview-router`, `nativeview-host-services` + `nativeview-clipboard` + `nativeview-system-env`, Environment `TraitKey`s, unified `nativeview-sync` / `nativeview-sync-view` / `nativeview-sync-web` / `nativeview-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; next step is wiring live OS host services + opt-in `<NativeView<CameraPreview>>` / `BlurSurface` in Studio.
