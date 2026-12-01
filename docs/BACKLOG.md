# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full clean-slate capability coverage lives in [docs/ui-maturity-audit.md](./ui-maturity-audit.md).

---

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [quality-audit.md](./quality-audit.md))

- [ ] **Landed without gates (2026-11-29): verify, review, finish**. At the user's request the top-layer round-2 host commits (`feaa68e7f`…`3e2fd0d53`: Apple/AppKit/UIKit + SwiftUI on the shared policy, `anchor_node_id` exclusion, one overlay focus outcome for every native host, per-language `OverlaySlab`, WIP Flutter adoption) landed with **no builds or tests**.
  - **Verify first**: workspace `cargo check --all-targets`, `cargo clippy --workspace --all-targets -D warnings`, `codegen abi --check` (last green on `c3773fc1e`), macOS shell CMake + ctests, iOS suite, every host-cxx consumer (GTK, Qt Widgets/Quick, Windows on `samuel-pc`), host-swift / swiftui-kit, Flutter, then the Web E2E.
  - **Pending fresh-eyes reviews**: top-layer R3 (the commits above), Core Controls C R2 (`6b76f52b3`, `9ea6afb1e`), `@container` R4 (`b6b008be5`).
- [ ] **Top-layer R2 review leftovers (verify which the landed commits closed)**: `same_overlay` must compare `anchor_node_id` (+ `static_assert(sizeof(NveOverlayItem) == 32)`); Qt Quick `step_tab` allocates and sorts a vector per recursion level per Tab; host tests for a removed opener, nested modals and a popover inside a modal.
- [ ] **Subtree-scoped retained-scene resync after a pseudo-state relayout**: a `:hover` / `:focus` `StateRules` box patch (`display`, `position`, size) re-runs layout and then `sync_full_scene` (`skia/src/interaction.rs`, `focus.rs`). `skia_hover_layout_patch_full_resync_500_nodes` measures ~825 µs per enter/leave pair vs ~15 µs for a paint-only patch (`skia_hover_paint_patch_500_nodes`, M-series, 500 cards). Needs the layout pass to report the nodes whose box changed (Taffy/Yoga dirty-propagation output) so the retained scene resyncs only those plus their stacking scopes.
- [ ] **`[INV:max-650-lines]` for every language**: `check_production_file_sizes` (`arch-invariants/src/hygiene.rs`) only counts `.rs`. Extend it to `.mm/.m/.h/.hpp/.cpp/.c/.swift/.kt/.java/.dart/.ts/.tsx/.mjs/.js` (same test / bench / `.generated.` exemptions) and split the non-Rust production files still over the cap, among them the GTK / Qt reconcilers and `hosts/web-shell/e2e/run_e2e.mjs` (~3.2k).
- [ ] **Backend slimming (approved plan)**: execute [docs/design/backend-slimming.md](./design/backend-slimming.md) S7b–S13 (S7a landed: `nve-store::lru`, `nve-layout::image_place`, `nve-resources` + X5 `ResourceLoader` + X9 C ABI + Q1 22.9 µs bench, `skia` −3,948 LOC; S6 landed: `FrameClock`, `FrameWaker`, bitmask `FrameTickRegistry`; S5 landed: single close-request & modal path across all 9 native hosts + platform-native Web; S4 landed: scene-fact registry, `nve new scene-fact`, guard; S3 landed: input extension points; S2 landed: `nve new module` scaffolding, discovered Direct-FFI specs, generic `nve_policy!` generator) on the S0 placement guards (`arch-invariants/src/placement/`).
  - Guards not in S0 because they have nothing to check yet: `NO_FFI_TARGETS` (S8, Flutter web Dart copy).
  - **`focusable` fact cost**: `fill_focusable` (runtime `scene_facts.rs`) is skipped when neither the store nor a cascade input changed (`DeriveInputs`, `5764b9cab`), but every frame whose store commit changed anything still rewrites all `node_capacity` slots (an O(depth) ancestor check per self-focusable node). Once a large-tree bench (10k+ nodes, few changes per frame) shows it in `publish_us`, re-derive only the dirty / moved slots and the subtrees whose `Interaction`, `Overlay` or cascaded `display` changed, like `box_kinds`' targeted re-resolution.
  - `nve_policy!` follow-ups: `POLICY_READ_GAPS` (Android `NveBitmapCache` and `hosts/apple-common` apply no failed-decode backoff, S7); `hosts/qt-shell` and `hosts/flutter-plugin` image caches read no image-cache policy at all (not listed consumers yet, S7); close-request keys stay in the scene-fact readers (string vocabulary with `isCloseRequestKey`, guarded by `close_request_guard`), not `nve_policy!` (integer families only).
  - Snapshot copies the §2.3 inventory missed: `hosts/qt-shell/NveQtImageCache.hpp` (7th image cache) and `packages/core/host-cxx/include/nve/host/urls.hpp` `openable_link` (hand-copied 8 KiB URL cap): both in the S7 / S8 baselines.
- [ ] **Tooling: `kache` compiler wrapper** (global `~/.cargo/config.toml` `rustc-wrapper`) stalled one proc-macro compile for 29 min and moved `target/*/incremental` directories mid-build, failing many crates. Agents currently verify with `RUSTC_WRAPPER= CARGO_INCREMENTAL=0`. Root-cause or scope the wrapper so cache hits never mutate a live target dir.

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnve_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **`nve.svg` native follow-ups ([INV:svg-native-every-host] landed)**
  - `mirror_directional`: native hosts receive no resolved per-node layout direction (`Layout.direction` is inherited and unresolved in the scene ABI); publish the resolved direction, then mirror pictures under RTL in the shared drivers (Web mirrors via CSS `[dir=rtl]`, Skia mirrors unconditionally).
  - Run the Direct2D `nve.svg` pixel suite (`windows_shell_d2d_svg_test.cpp`) live on Windows (`samuel-pc`).
  - Generate the Dart module-table mirror (`nve.canvas`, `nve.svg` field specs are hand-written in `flutter-plugin/lib/src/scene_painter.dart`).
  - **Generate the paint flags and their validation**: `PAINT_*` / `PAINT_*_CURRENT_COLOR` bits and `resolve_paint` are hand-copied into C++, Swift, Java and Dart, and only Rust `validate` rejects a `currentColor` flag without its paint or a non-zero `rgb` in a `currentColor` word. Describe the flag bits (named bits + "requires" relation) in `SVG_PICTURE_CODEC_DESC` so `codegen abi` emits constants and checks per host; move the rounding vectors into the shared fixture.
  - **Untinted `currentColor` = inherited text color**: untinted it is opaque black today; CSS gives it the inherited `color`. Needs the resolved text color as a host-scene fact (Skia's `PluginCanvas::inherited_text_color` is already there but unused by `SvgSkiaSystem`); on web set `color` on the `<svg>` and emit `fill="currentColor"` so a tint change restyles instead of re-serializing.
  - **Tint-invariant pictures**: a picture with no `currentColor` paint renders identically under any tint, yet Skia caches one picture per `(content_hash, tint)` and Windows / Qt / GTK / Apple redraw on every tint change. Record "has currentColor" once at validation and drop the tint from cache keys and redraw checks when clear.
  - **Static baked pictures**: `svg_picture!` decodes its words into an owned `SvgPicture` (an `Arc` per shape, hashed in `from_words`, `new`, and again on `intern`). Let `SvgPicture` borrow validated `&'static [u32]` words so baked icons intern without decode or rehash.
  - Rename C++ `svg::Paint` (a shape's resolved fill + stroke + width) to `ShapePaint`: Rust `nve_svg::Paint` is one paint source.

- [ ] **Skia renderer: promote hot plugin pictures to GPU textures only if replay is the bottleneck ([INV:plugins-native-skia])**
  - The picture cache is verified and finished (see CHANGELOG); `skia_plugins` shows warm SVG complex 1024 / canvas stress5k 1024 frames dominated by picture replay. Cache a texture per hot node only if a GPU (`skia-metal`) profile confirms replay, not upload or layout, dominates.

- [ ] **One Apple image cache for SwiftUI and UIKit/AppKit hosts (Slice 1B follow-up)**
  - `hosts/swiftui-kit` (`NveImageCache.swift`) and `hosts/apple-common` (`AppleImageCache`) still implement the same bucket/LRU/generation/failure/parking algorithm twice (policy constants are already generated from `nve_abi::image`); every review round re-finds drift between them. The design is not the blocker: one core returning `CGImage` + natural size serves both (`NSImage`/`UIImage` wrap `CGImage`), and the retained-mode callback protocol is a superset of the immediate-mode revision wake. The only blocker is packaging: SwiftPM rejects sources outside the package root, and Swift C++ interop would be viral to every importer. Path: move the core into a package both SwiftPM and CMake build, expose it through a small `extern "C"` API (opaque handle, `CGImageRef` + size out-params, C callback + context), and delete the Swift copy.

- [ ] **Direct-First Hybrid FFI, Generic `ByteTransport`, Lock-Free `ServiceSlots` & Host-Service Decoupling (Windows MSVC Verification; Phases 1–5 landed)**
  - **Live Windows MSVC verification**: run live MSVC `/W4 /WX` verification of `packages/modules/*/windows` + `hosts/windows-shell` on `samuel-pc`.

- [ ] **Track 3B — Native Host Linkage, Hardware Vulkan/D3D12 Verification & OS Parity (Post-Track 1B-2)**
  - Run live MSVC `/W4 /WX` & native Win32 keyboard/IME/UIA (`nve_accessibility_windows.dll`) verification on Windows (`samuel-pc`; implementation + portable/zero-alloc tests landed in `75d4dbb1`), bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnve_runtime` (zero throwaway C++/JNI/Swift rewrites), and run real hardware Vulkan/D3D12 Skia parity tests on Linux/Windows GPUs (`samuel-pc`).

- [ ] **Proposal: the runtime answers the top-layer press in one call (removes the Java / Dart / TS / C++ / Swift press ports)**
  - Today every scene host ports `nve_layout::top_layer_press` (pinned by the `codegen abi` vectors, [INV:top-layer-policy-conformance]) and, so a press between frames still works, copies the overlay items plus a `nodeCapacity` parent-link snapshot per frame while an overlay is open (Java / Dart / TS: grow-only scratch, but still an O(slots) copy per frame).
  - Proposal: a runtime slot `press_top_layer(handle, x, y, out_press, out_dismissed, cap)` that hit-tests (deepest painted node), runs the reference over the live scene and returns `{outcome, modal_barrier}` plus the dismissed ids; hosts send the closes (or the runtime enqueues them) and stop at `modal_barrier`.
  - Gains: one implementation instead of six, no tree capture, no vectors to keep in sync, the hit contract enforced by construction. Costs: one owner-thread FFI round trip per pointer DOWN (the runtime hit test is already one), the press can no longer be decided while the scene is acquired (`inFrame`: hosts must defer it like `send`), and native-toolkit hosts (AppKit / UIKit / GTK / Qt / Win32), which hit-test their own widgets, would have to switch to the runtime's painted hit or keep a port.
  - Decide with a prototype on Android + Flutter (DOWN latency, inFrame deferral) before deleting any port.

- [ ] **TV, Watch & Spatial Platform Backends — On-Device TV & Android TV Host Follow-Ups (`f08be669` landed)**
  - Engine (`nve-tv`), backend key interceptor, `nve-tv-web` controller, Kitchen Sink `?tv=1` / `#nve-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, and Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad_e2e.mjs`) are landed; remaining: physical on-device Tizen/webOS hardware validation and Android TV host forwarding of Back (consumed by the Activity).

---

## P1 — UI & OS Capability Maturity (from [ui-maturity-audit.md](./ui-maturity-audit.md))

- [ ] **Layout-neutral `outline` focus-ring primitive (removes the focus exemption in the border-width guard)**
  - Today every focus ring is drawn as a border (`ControlColors::focused` → 2px, `on_focus_visible_with(|p| p.border(2.0, …))` in `interactive.rs`, `tooltip.rs`, `bottom_sheet.rs`, `split_pane.rs`), so focusing a control shifts layout by 1–2px. `packages/tools/arch-invariants/src/state_border_guard.rs` temporarily exempts `focus` conditions and `on_focus*_with` patches.
  - Add an `outline { width, color, offset }` style that never affects layout across `TypedStyle` / `PendingStylePatch` state rules, `nve-tables` visual table + codegen ABI (6 host languages), web CSS `outline`/`outline-offset`, Skia raster (stroke outside/inside the border box, damage rect inflated by width+offset), and native hosts (Apple/Android/GTK/Qt/Win32 scene readers).
  - Move every `nve-ui` focus ring onto it, delete the guard's focus exemption, and promote the guard to `[INV:ui-focus-ring-outline]` (focus never changes border width) with a Skia↔web pixel parity test and a Chrome CDP keyboard-Tab zero-jump check.

- [ ] **Close-Request Host Follow-Ups ([INV:close-request-single-path] landed across all 9 native hosts + Web)**
  - Focus in SwiftUI, UIKit and Flutter: SwiftUI tracks focus only from its native text inputs' `focus` / `blur` (other controls never take focus; inert content is unmounted, no Tab trap / opener restore), UIKit restores only focused text inputs and has no hardware-keyboard Tab trap, and Flutter moves focus only on a primary press (`PressFocus.pressFocusTarget`): no Tab traversal, modal trap or opener restore when an overlay closes.
  - Win32 / Direct2D top-layer paths (`NveWinOverlay.cpp` focus, D2D scrim) are tested only through the portable core on macOS: run `nve_windows_shell_test` on `samuel-pc`.
  - Native `nve pair` client: the pair server never routes close requests (the paired host owns the scene; the Web client's browser close watchers close natively). A future native pair client needs a wire message carrying the app's `DispatchResult::CLOSE_REQUEST` for the dispatched `EventBatch`, routed client-side through `LaidOutScene::dispatch_routing_close_request`.

- [ ] **Tier-1 Core Controls Follow-Ups (Slice C landed)**
  - `Tabs` (`TabsContext::register_tab`) keeps the render-order roster that broke `RadioGroup` on keyed reorders (Dioxus re-runs moved children in pre-move order; never unregisters): make it data-driven like `RadioGroup` or derive order from the live tree.
  - Focus event delivery diverges: Web `focusin`/`focusout` reach the nearest ancestor listener, native hosts (`DioxusSurface`, `skia-shell`) only the target. Pick one semantics for all hosts and guard it.
  - `Dialog` / `Sheet` still restore focus on Web through the DOM `data-nve-return-focus` branch of `packages/modules/web-html/web/src/overlay.rs` (the listbox no longer uses it): move overlay return focus into the shared runtime focus-unmount recovery ([INV:focus-unmount-recovery]) for every host, then delete that branch.
  - Studio cold-SSG hydration reports 2 mismatches at `sync-keychain-status`: `nve-studio-workspace` defaults to `secure-store`, so the native SSG prerender cdylib (`examples/nve-docs-site/src/bin/nve_docs_site/examples.rs`) renders the keychain editor row while the wasm client compiles the `not(secure-store)` branch. Prerender with the client's feature set (or make the keychain row a runtime capability instead of a `cfg`), then re-green suite 8 of `run_e2e.mjs`.
  - C ABI apps (`CAbiAppAdapter`, `nve_export_app!`) expose no async poll entry, so `NveApp::poll_work` tasks (timers, fetches) of dylib-loaded apps never run; in-process `NveAppAdapter` / `DioxusRuntimeApp` and the Web shell poll them through the runtime `WakeBridge`. Add an `NveSurfaceApi` poll slot + wake callback.

- [ ] **Desktop OS Polish Follow-Ups (Frameless Titlebar Drag / Snap Layouts, Linux D-BusMenu & Live Windows Verification)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), and Direct-FFI native menu bars, context menus & system tray (`packages/modules/desktop-menu`, zero GTK3/`muda`/`tray-icon`, Slice C + Round-1 hardening across all 7 desktop/web hosts, incl. async `g_bus_watch_name` + pure GIO `org.kde.StatusNotifierItem` export on GTK4) are landed; remaining work is optional `com.canonical.dbusmenu` export for Linux SNI tray submenus, custom frameless titlebar drag / Windows 11 Snap Layouts, and live Windows Win32 (`samuel-pc`) + Linux desktop runtime verification.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `nve-router` (`RouterProvider` / `TabRouterProvider`, Mobile Navigation Slice 2) must drain `take_pending_url()` on mount and on `url_received` (bounded to `MAX_PENDING_URLS`), the way `examples/studio-workspace` already does.
  - `hosts/skia-shell` has inbound OS deep-link delivery on macOS (opt-in `kAEGetURL` hook via `NativeLinking::install_macos_get_url_guard`), but Windows and Linux `skia-shell` still lack inbound OS deep-link hooks; live Win32, Linux GIO, and Android APK linking paths are not run on macOS (desktop JNI + Robolectric + MinGW/C11 cross-checks only).

- [ ] **CSS `@container` Query Follow-Ups (size queries landed)**
  - Named containers (`container-name`, `@container <name> (...)`) and container-relative units (`cqw`/`cqh`/`cqi`/`cqb`).
  - Native OS-widget hosts (UIKit/AppKit/Android Views/GTK/Qt/Compose) read `nve.visual` rows straight from the zero-copy published table slabs, so `@media` / `@container` / state visual overrides never reach them (layout rects already do). Publish resolved responsive overrides once per frame in the scene export (a sparse override table in `NveSceneView`, runtime ABI bump + all five `SceneReader`s), then guard host parity.
  - The opt-in Yoga engine evaluates neither `@media` nor `@container` (debug builds warn once per engine).
  - Scene base-row style bypasses (audited by the `[INV:single-style-cascade]` ratchet): Skia box shadows (`oracle_display_list.rs`, `retained/emit.rs`, `paragraph_arena.rs`), paragraph content insets (`hit_test_helpers::paragraph_content_insets`), unanchored overlay insets (`overlay_scene.rs`), `scroll_axes_allow` overflow, and Skia text-input padding (`text_input.rs`) read base `Layout` / `Visual` rows, so an `@media` / `@container` / state patch of those properties is ignored there. Route each through `StyleCascade` and lower the ratchet.
  - Taffy-internal base-`display` reads outside the responsive gate: `transform_cb.rs` containing-block walk and inline paragraph compile (`paragraph/compile.rs`, honors `show_on` but not an `@media` / `@container` `display` on an inline span).
  - Writing modes: `ContainerEnv` treats inline-size as width; it needs logical axes once NVE gains vertical writing modes.

- [ ] **Real-Yoga CI Coverage for `nve-layout-yoga`**
  - Without `RN_REACT_COMMON_DIR` every Yoga test skips and `cfg(nve_has_rn_yoga)` sources are never compiled, which hid a `c_api/yoga_shim.cpp` use-before-declaration build break (fixed with Slice B). Against RN `main` `ReactCommon/yoga`, 3 tests also fail on `origin/main`: `measure_root` min-width/aspect-ratio (got 300x150, want 120x60), `paragraph_yoga_tests` inline counter width growth, and `parity_units` `font_size 0` zero-height. Pin an RN Yoga revision, fetch it in `check-all.sh`, set `NVE_REQUIRE_YOGA=1`, and root-cause those 3.

- [ ] **Deferred OS Capability Modules (Deleted Pure-L0 Stubs)**
  - The 7 pure-L0 stub crates (`audio`, `fonts`, `location`, `notifications`, `sensors`, `share`, `web-auth`) were deleted in Step 1 Part B because they had zero real OS implementations. Re-introduce each module only when backed by real OS APIs (CoreAudio/WASAPI/AAudio, CoreText/DirectWrite/Fontconfig, CoreLocation/FusedLocation, UNUserNotificationCenter/WinRT Toast/NotificationManagerCompat, CoreMotion/SensorManager, UIActivityViewController/Android ShareSheet, ASWebAuthenticationSession/CustomTabs) and verified on real targets.

- [ ] **Native `WebView` & `VideoPlayer` Adapters for Windows / GTK / Qt / Flutter**
  - Apple `packages/modules/native-views/apple` ships real `NSVisualEffectView`/`WKWebView`/`AVPlayer`, Windows ships real DWM blur, and Flutter ships real `BackdropFilter`. Counter-only `nullptr` WebView/VideoPlayer stubs and self-blur hacks were removed from Windows/GTK/Qt/Flutter; implement real WebView2/MediaFoundation, WebKitGTK/GStreamer, QtWebEngine/QtMultimedia, and platform-view adapters when needed.

- [ ] **Foreign Framework `<Island>` Compositor Runtime**
  - Spec-only `packages/core/interop/src/handoff.rs` was deleted in Step 1 Part B because zero runtime mounting existed. Design and build real native view-hierarchy and GPU texture handoff (`IOSurface`/`AHardwareBuffer`/`DXGI`/`DMA-BUF`) only when an end-to-end host compositor requires it.

---

## Postponed / Long-Horizon

- [ ] **L4 Gold-Standard Standalone Cross-Platform Camera (`react-native-vision-camera` Bar)**
  - `packages/modules/camera` intentionally retains only the typed `CameraPreview` `NativeViewSpec`, 40B `#[repr(C)]` `CameraFrameWireLayout`, and pluggable VisionCamera v5 hybrid adapter contracts (`@protocol NveVisionCameraAppleBridge`, `NveVisionCameraAdapter.kt`, `HybridCameraSession`). All incomplete standalone platform stubs (`NativeCamera`, `InMemoryLinuxCameraBridge`, `InMemoryWindowsMediaCaptureBridge`, standalone `AVCaptureSession`/`CameraX`/`getUserMedia` wrappers) were removed.
  - Shipping a true L4 standalone cross-platform camera requires a dedicated multi-milestone effort covering:
    - Real hardware device/lens discovery (wide, ultra-wide, telephoto, logical multi-cam, continuity/external cameras) and explicit format negotiation (4K, HDR10/Dolby Vision, 60/120/240fps, aspect ratios, stabilization modes).
    - Lifetime-safe zero-copy GPU frame processors (`CVPixelBufferRetain`/`Release`, `AHardwareBuffer_acquire`/`release`, `ID3D11Texture2D`, PipeWire `DMA-BUF`, Web `requestVideoFrameCallback`) with synchronous worklet/callback backpressure.
    - Production photo capture (RAW/HEIF/JPEG, flash, HDR, quality/speed prioritization, EXIF/orientation) and hardware video+audio muxing (`AVAssetWriter`, `MediaCodec`/`MediaMuxer`, Media Foundation Sink Writer, GStreamer/PipeWire) with pause/resume and disk-full recovery.
    - Full camera controls (tap-to-focus/exposure metering, ISO/shutter/EV, optical/digital zoom ramps, torch, OIS/EIS, sensor/device rotation handling) and OS lifecycle hardening (backgrounding, phone call / audio-session interruptions, thermal throttling, permissions).
    - Real physical device QA matrix across iOS, Android (LEGACY/LIMITED/FULL/LEVEL_3), macOS, Windows, Linux, and Web browsers.

- [ ] **Cross-Platform `<ShaderView>` / Portable Shader Effects (`packages/modules/shader`)**
  - Standalone opt-in module for custom GPU fragment/effect shaders (typed uniform buffers via `FlatResource`, zero core/backend coupling), lowering one portable shader authoring/IR subset to each host's native consumer: SkSL (`SkRuntimeEffect` on Skia, `RuntimeShader`/AGSL on Android 13+), WGSL/GLSL ES 3.00 (WebGPU/WebGL2 on Web), MSL/Metal AIR (Apple / SwiftUI `[[stitchable]]` / `CAMetalLayer`), SPIR-V/GLSL (Flutter Impeller, Qt 6 `qsb`, GTK4), and DXBC/D3D12 interop (Windows).
  - **Build-time path (default candidate)**: pure-Rust `naga` (already `wasm32`-clean with WGSL, GLSL ES 3.00, SPIR-V, MSL, HLSL) plus a small SkSL/AGSL backend for `nve codegen` / proc-macro emission, paired with Skia's persistent pipeline cache (`fPersistentCache`) or Graphite precompile.
  - **Runtime / SDUI / Studio node-graph path (watch list)**: re-evaluate [Shokado](https://shokado.org/) (zero-dep MIT C structured-SSA IR, untrusted-input sandbox, runtime linking, CPU VM for headless tests, direct SPIR-V/AIR/DXIL without LLVM/DXC) if we add wire-delivered SDUI shaders or a Studio visual shader graph — would require WGSL, GLSL ES 3.00, SkSL/AGSL, and broader DXIL/Metal coverage (either upstreamed or contributed).

- [ ] **Native Enriched Markdown Renderer & Rich-Text Input (`enriched-markdown` Bar)**
  - Reference benchmark: [software-mansion/enriched-markdown](https://github.com/software-mansion/enriched-markdown) (MIT, native text rendering & rich-text editing with Markdown output, zero WebViews). NVE already has pure-Rust GFM/MDX parsing and a 13-language keyword highlighter in `nve-mdx`, docs-oriented renderers in `nve-docs`, and engine-level inline rich-text paragraphs (`NveParagraphSpan`) + native selectable text; this covers promoting and extending them into first-class reusable app primitives (standalone opt-in module / `nve-ui` surface, zero core/backend coupling).
  - **Read-only `<MarkdownView>`**: full CommonMark + GFM (tables, task lists, strikethrough, link pills, custom long-press/context menus, custom block renderers embedded inside native body text), **real-time LLM/AI streaming** (incremental block/inline parsing without full re-parse/relayout churn), RTL, Dynamic Type, and semantic HTML / VoiceOver / TalkBack / UIA / AT-SPI accessibility.
  - **Rich-text `<MarkdownInput>`**: live-styled native text editor (headings, lists, inline formatting, links, mentions) outputting clean Markdown, built on NVE's native text-input / IME / UAX #29 selection primitives instead of a WebView.
  - **Opt-in heavy add-ons** (separate feature/crates so apps not using them pay zero binary size): block & inline **LaTeX math** (e.g., [RaTeX](https://ratex.lites.dev/) or native math layout with spoken-text screen-reader labels) and **tree-sitter** AST/semantic syntax highlighting for fenced code blocks (beyond the lightweight lexical highlighter below).

- [ ] **Lightweight Lexical Syntax Highlighting (`limn-hl` Candidate, Replacing `nve-mdx`'s Hand-Rolled Scanner)**
  - Evaluate [ekesti/limn](https://github.com/ekesti/limn) (`limn-hl` crate, MIT): pure-Rust, zero runtime dependencies, bytecode-driven grammars with selective `lang-*` Cargo features, offline language detection, and zero-copy `each_token` streaming (~190–330 MB/s in Rust; identical tokens across Rust/JS/TS/Go/Zig/C99).
  - Default lightweight highlighting tier for `nve-mdx` / `nve-docs` (replacing the hand-rolled 13-language scanner in `packages/framework/mdx/src/highlight*.rs`), `<MarkdownView>` fenced code blocks, and Studio code viewers where `wasm32` binary size and synchronous streaming speed matter; reserve opt-in `tree-sitter` for AST/semantic highlighting.

- [ ] **Layout Specialization & AOT Style Packing (`TaffyStoreLayout` Fast Paths, Profile-Gated)**
  - Gate on real profiles showing Taffy box math (not text shaping, GPU rasterization, or full-scene resync) as the frame bottleneck (cold Flex is ~150–400 ns/node; incremental cached relayout ~1–20 µs).
  - **AOT static style packing**: compile static `TypedStyle` presets into `const` packed `NodeStore` word rows so static component styles apply via direct copy/slice with zero runtime normalization.
  - **Monomorphic fast-path kernels (not per-component machine-code AOT)**: maintain a per-container fast-path bitmask updated on style write (e.g., `SIMPLE_FLEX_SINGLE_LINE` — no wrap, `order`, baseline, `aspect-ratio`, or Grid; `PURE_FIXED_BOX` — definite `width`/`height` + inset positioning) so common containers execute a tiny, zero-alloc single-pass kernel and fall back to full Taffy on any uncommon feature (zero I-cache bloat, zero dual-engine CSS spec drift, full dynamic-tree & hot-reload support).
  - **Runtime Taffy overhead wins**: reusable arena/bump scratch buffers instead of per-container `Vec` allocations, `contain: layout size` boundaries to cap ancestor cache invalidation, and list/grid virtualization so offscreen rows skip layout entirely.
  - **Avoid general per-component AOT layout** (dynamic text shaping, composition slots, `@media`/`@container` combinatorics, L1 I-cache thrashing, and Flexbox/Grid spec divergence); consider specialized/SIMD-vectorized compiled cell kernels only for homogeneous high-fanout views (10k+ identical rows/cards) or constrained embedded targets.

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nve-rpc-wire` `89a67c3f` & Slice 2B `nve-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nve::service]` / `#[nve::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nve-ui`, `nve-router`, `nve-host-services` + `nve-clipboard` + `nve-system-env`, Environment `TraitKey`s, unified `nve-sync` / `nve-sync-dioxus` / `nve-sync-web` / `nve-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; next step is wiring live OS host services + opt-in `<NativeView<CameraPreview>>` / `BlurSurface` in Studio.
