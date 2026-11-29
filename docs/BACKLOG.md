# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full clean-slate capability coverage lives in [docs/ui-maturity-audit.md](./ui-maturity-audit.md).

---

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [quality-audit.md](./quality-audit.md))

- [ ] **Landed without gates (2026-11-29): verify, review, finish**. At the user's request the top-layer round-2 host commits (`feaa68e7f`…`3e2fd0d53`: Apple/AppKit/UIKit + SwiftUI on the shared policy, `anchor_node_id` exclusion, one overlay focus outcome for every native host, per-language `OverlaySlab`, WIP Flutter adoption) landed with **no builds or tests**.
  - **Verify first**: workspace `cargo check --all-targets`, `cargo clippy --workspace --all-targets -D warnings`, `codegen abi --check` (last green on `c3773fc1e`), macOS shell CMake + ctests, iOS suite, every host-cxx consumer (GTK, Qt Widgets/Quick, Windows on `samuel-pc`), host-swift / swiftui-kit, Flutter, then the Web E2E.
  - **Pending fresh-eyes reviews**: top-layer R3 (the commits above), Core Controls C R2 (`6b76f52b3`, `9ea6afb1e`), `@container` R4 (`b6b008be5`).
- [ ] **Scene facts table (ABI v12, backend-slimming X8)**: `NveSceneView.facts` = `{fact_id: xxh64, stride, count, ptr}` declared once in a Rust registry with generated typed accessors in all 5 `SceneReader`s; first facts `close_target` (runtime topmost close-request target), topmost modal / inert root, and `top_layer_states` moved off the ad-hoc reserved pointer; `[INV:scene-facts-registered]`. `anchor_node_id` stays a per-overlay record field. See [docs/design/backend-slimming.md](./design/backend-slimming.md) §3.2.
- [ ] **Top-layer adoption on Android / Compose / Flutter**: Compose `NveSurface.kt` `BackHandler`, Flutter `nve_canvas_controller.dart` and Android `NveOverlayLayer.java` close `topmostDismissibleOverlayId` on Back, so a modal that must not close on `Escape`/Back still closes. Re-point them (and the WIP Flutter `OverlaySlab` adoption) at the v12 `close_target` fact instead of porting `TopLayerPolicy` again; Android predictive-back reads it before dispatch.
- [ ] **Top-layer R2 review leftovers (verify which the landed commits closed)**: drop the legacy Rust `"Esc"` close key (`validated.rs`); ignore auto-repeat `Escape` for close requests once in the runtime; extend `close_request_guard` from `framework/ui` Rust to `hosts/**` (`.mm/.cpp/.kt/.java/.dart/.swift/.ts`); `same_overlay` must compare `anchor_node_id` (+ `static_assert(sizeof(NveOverlayItem) == 32)`); Qt Quick `step_tab` allocates and sorts a vector per recursion level per Tab; host tests for a removed opener, nested modals and a popover inside a modal.
- [ ] **`[INV:max-650-lines]` for every language**: `check_production_file_sizes` (`arch-invariants/src/hygiene.rs`) only counts `.rs`. Extend it to `.mm/.m/.h/.hpp/.cpp/.c/.swift/.kt/.java/.dart/.ts/.tsx/.mjs/.js` (same test / bench / `.generated.` exemptions) and split the non-Rust production files over the cap, among them `host-dart scene_reader.dart`, `host-java SceneReader.java`, `host-ts scene_reader.ts`, `NveAppleSceneReconciler.mm`, the GTK / Qt reconcilers, `NveScene.kt`, `NveSceneRenderer.java`, `hosts/web-shell/e2e/run_e2e.mjs` (~3.2k). Over-cap Rust tests too: `focus_and_virtual_list_tests.rs`, `arch_invariants.rs`.
- [ ] **Backend slimming (approved plan)**: execute [docs/design/backend-slimming.md](./design/backend-slimming.md) S1 (`nve-test-support`, `nve-golden`) → S2 (`nve new module` scaffolding, discovery-based Direct-FFI specs, `#[nve_policy]`) → S3–S13 on the S0 placement guards (`arch-invariants/src/placement/`). Image cache over FFI gated by a 500-image bench; if generated bindings are too slow, define our own thin FFI (Expo Modules 2.0 JNI-style).
  - Guards not in S0 because they have nothing to check yet: `extension-point-has-consumers` (lands with the first extension point, S3), `scene-facts-registered` (S4), `module-scaffold-roundtrip` (S2), `NO_FFI_TARGETS` (S8, Flutter web Dart copy). S2's `#[nve_policy]` replaces the hand-listed `policy_constants::MANIFEST`.
  - Snapshot copies the §2.3 inventory missed: `hosts/qt-shell/NveQtImageCache.hpp` (7th image cache) and `packages/core/host-cxx/include/nve/host/urls.hpp` `openable_link` (hand-copied 8 KiB URL cap): both in the S7 / S8 baselines.
- [ ] **Tooling: `kache` compiler wrapper** (global `~/.cargo/config.toml` `rustc-wrapper`) stalled one proc-macro compile for 29 min and moved `target/*/incremental` directories mid-build, failing many crates. Agents currently verify with `RUSTC_WRAPPER= CARGO_INCREMENTAL=0`. Root-cause or scope the wrapper so cache hits never mutate a live target dir.

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnve_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **`nve.svg` native follow-ups ([INV:svg-native-every-host] landed)**
  - `mirror_directional`: native hosts receive no resolved per-node layout direction (`Layout.direction` is inherited and unresolved in the scene ABI); publish the resolved direction, then mirror pictures under RTL in the shared drivers (Web mirrors via CSS `[dir=rtl]`, Skia mirrors unconditionally).
  - Run the Direct2D `nve.svg` pixel suite (`windows_shell_d2d_svg_test.cpp`) live on Windows (`samuel-pc`).
  - Generate the Dart module-table mirror (`nve.canvas`, `nve.svg` field specs are hand-written in `flutter-plugin/lib/src/scene_painter.dart`).
  - **`currentColor`-aware tint**: `tint` replaces the whole RGBA of every paint, so duotone icons (`fill="currentColor" fill-opacity=".4"`) turn opaque and fixed colors inside a `currentColor` icon get recolored. `SvgPicture::from_markup` knows which paints were `currentColor`: carry `PAINT_CURRENT_FILL` / `PAINT_CURRENT_STROKE` flags in `SVG_PICTURE_CODEC_DESC`, tint only those paints and multiply by their stored alpha, in `effective_colors` and every mirrored native driver + the shared fixture.

- [ ] **Skia renderer: verify and finish the native plugin picture cache ([INV:skia-only-rasterizer], [INV:plugins-native-skia]; landed ungated in `c9a3f914e` + `23b2625c5`)**
  - **Run the skipped gates**: the last review fixes (isolation by default via `SkiaTableSystem::composites_src_over`, cache-owned counters, `MAX_SKIA_PLUGINS = 8192`, `CanvasPaintSize::scale_factor` removal, new `gpu/plugin_pictures_tests.rs` cases) and the rebase onto `f837878b1` (typed positive SVG `viewBox`) landed without compiling: run `cargo clippy --all-targets -D warnings` + `cargo test` for `nve-backend-skia`, `nve-canvas`, `nve-canvas-skia`, `nve-svg-skia`, `nve-skia-shell`, `nve-arch-invariants`, `nve-docs-site` (and `nve-canvas-web` on `wasm32`), the SVG goldens, then `./scripts/check-all.sh --quick`.
  - **Bench after-numbers**: rerun `cargo bench -p nve-bench --bench skia_plugins` and record before/after (time + Rust allocs/frame) against the slice-0 baseline (`598a58f1f`: e.g. SVG complex 1024 cold 518 ms / warm 91 ms / zoom 143 ms; canvas stress5k 1024 cold 399 ms / zoom 409 ms) in the CHANGELOG entry.
  - **Evict pictures of removed nodes**: per-presenter `PluginPictureCache` entries linger until LRU eviction or slot reuse (correct, but they pin `SvgCache` sub-pictures after an SVG trim); route node removals to the presenter caches.
  - **Picture byte accounting**: verify `Picture::approximate_bytes_used` counts large path data (100k-point translucent polyline) so the 16 MiB budget bounds real memory.
  - **Missing coverage**: `Svg::mirror_directional` (RTL) pixel test, multi-plugin node with a translucent post-draw `clear` (shared `PluginCanvas::has_content`), GPU (`skia-metal`) run of the picture cache + context-loss tests.
  - **Port the deleted software `BorderRing` coverage tests** (removed with `src/raster/clip.rs`) to Skia border pixel tests: square inner miter, inner arc radius `r - w`, sub-pixel widths, width >= half the box fills it.
  - **Optional**: promote hot plugin pictures to GPU textures only if benches show picture replay as the bottleneck.

- [ ] **One Apple image cache for SwiftUI and UIKit/AppKit hosts (Slice 1B follow-up)**
  - `hosts/swiftui-kit` (`NveImageCache.swift`) and `hosts/apple-common` (`AppleImageCache`) still implement the same bucket/LRU/generation/failure/parking algorithm twice (policy constants are already generated from `nve_abi::image`); every review round re-finds drift between them. The design is not the blocker: one core returning `CGImage` + natural size serves both (`NSImage`/`UIImage` wrap `CGImage`), and the retained-mode callback protocol is a superset of the immediate-mode revision wake. The only blocker is packaging: SwiftPM rejects sources outside the package root, and Swift C++ interop would be viral to every importer. Path: move the core into a package both SwiftPM and CMake build, expose it through a small `extern "C"` API (opaque handle, `CGImageRef` + size out-params, C callback + context), and delete the Swift copy.

- [ ] **Direct-First Hybrid FFI, Generic `ByteTransport`, Lock-Free `ServiceSlots` & Host-Service Decoupling (Windows MSVC Verification; Phases 1–5 landed)**
  - **Live Windows MSVC verification**: run live MSVC `/W4 /WX` verification of `packages/modules/*/cxx/windows` + `hosts/windows-shell` on `samuel-pc`.

- [ ] **Track 3B — Native Host Linkage, Hardware Vulkan/D3D12 Verification & OS Parity (Post-Track 1B-2)**
  - Run live MSVC `/W4 /WX` & native Win32 keyboard/IME/UIA (`nve_accessibility_windows.dll`) verification on Windows (`samuel-pc`; implementation + portable/zero-alloc tests landed in `75d4dbb1`), bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnve_runtime` (zero throwaway C++/JNI/Swift rewrites), and run real hardware Vulkan/D3D12 Skia parity tests on Linux/Windows GPUs (`samuel-pc`).

- [ ] **TV, Watch & Spatial Platform Backends — On-Device TV & Android TV Host Follow-Ups (`f08be669` landed)**
  - Engine (`nve-tv`), backend key interceptor, `nve-tv-web` controller, Kitchen Sink `?tv=1` / `#nve-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, and Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad_e2e.mjs`) are landed; remaining: physical on-device Tizen/webOS hardware validation and Android TV host forwarding of Back (consumed by the Activity).

---

## P1 — UI & OS Capability Maturity (from [ui-maturity-audit.md](./ui-maturity-audit.md))

- [ ] **Layout-neutral `outline` focus-ring primitive (removes the focus exemption in the border-width guard)**
  - Today every focus ring is drawn as a border (`ControlColors::focused` → 2px, `on_focus_visible_with(|p| p.border(2.0, …))` in `interactive.rs`, `tooltip.rs`, `bottom_sheet.rs`, `split_pane.rs`), so focusing a control shifts layout by 1–2px. `packages/tools/arch-invariants/src/state_border_guard.rs` temporarily exempts `focus` conditions and `on_focus*_with` patches.
  - Add an `outline { width, color, offset }` style that never affects layout across `TypedStyle` / `PendingStylePatch` state rules, `nve-tables` visual table + codegen ABI (6 host languages), web CSS `outline`/`outline-offset`, Skia raster (stroke outside/inside the border box, damage rect inflated by width+offset), and native hosts (Apple/Android/GTK/Qt/Win32 scene readers).
  - Move every `nve-ui` focus ring onto it, delete the guard's focus exemption, and promote the guard to `[INV:ui-focus-ring-outline]` (focus never changes border width) with a Skia↔web pixel parity test and a Chrome CDP keyboard-Tab zero-jump check.

- [ ] **Close-Request Host Adoption (Runtime ABI v10; [INV:close-request-single-path] landed in the runtime, `nve-ui` and skia-shell)**
  - Kotlin / Java (Android, Compose) and Dart (Flutter) hosts: delete every host-side `Escape` / Back overlay close and forward a plain `KeyDown` (`"Escape"` / `"GoBack"`); paint `NveOverlayItem::backdrop_color`; read `topLayerState(id)` instead of walking ancestors. GTK, Qt, Windows, AppKit / UIKit and SwiftUI are done on the shared policy (`nve/host/top_layer_policy.hpp`, `NveHost.TopLayerPolicy`).
  - Focus in SwiftUI and UIKit: SwiftUI has no node focus model (inert content is unmounted, no Tab trap / opener restore), and UIKit restores only focused text inputs and has no hardware-keyboard Tab trap. The tvOS remote `.exit` key is still forwarded as `"Back"`, not the close-request key `"GoBack"`.
  - Win32 / Direct2D top-layer paths (`NveWinOverlay.cpp` focus, D2D scrim) are tested only through the portable core on macOS: run `nve_windows_shell_test` on `samuel-pc`.
  - Native `nve pair` client: the pair server never routes close requests (the paired host owns the scene; the Web client's browser close watchers close natively). A future native pair client needs a wire message carrying the app's `DispatchResult::CLOSE_REQUEST` for the dispatched `EventBatch`, routed client-side through `LaidOutScene::dispatch_routing_close_request`.

- [ ] **`ShowOn` / media-query display-none never reaches the scene (native live kitchen-sink suites fail)**
  - `resolve_effective_box_flags` hides a `ShowOn(MediaQuery::max_width(899))` subtree (kitchen-sink `ks-mobile-nav` at 1280 px) only in layout. `host::is_display_none` does not see it, so native hosts mount those nodes as visible with a 0x0 rect. With `NVE_TEST_KITCHEN_SINK_DYLIB` set this fails `gtk_shell_test.cpp:452`, `qt_shell_test.cpp:513` and `windows_shell_test.cpp:209`. Likely from the container-query commits `d965f3170` / `4f0c9ccc2` / `b85bedea0`. Publish the effective display state in the scene and add a guard.

- [ ] **Tier-1 Core Controls Follow-Ups (Slice C landed)**
  - `Tabs` (`TabsContext::register_tab`) keeps the render-order roster that broke `RadioGroup` on keyed reorders (Dioxus re-runs moved children in pre-move order; never unregisters): make it data-driven like `RadioGroup` or derive order from the live tree.
  - Focus event delivery diverges: Web `focusin`/`focusout` reach the nearest ancestor listener, native hosts (`DioxusSurface`, `skia-shell`) only the target. Pick one semantics for all hosts and guard it.
  - `Dialog` / `Sheet` still restore focus on Web through the DOM `data-nve-return-focus` branch of `packages/modules/web-html/web/src/overlay.rs` (the listbox no longer uses it): move overlay return focus into the shared runtime focus-unmount recovery ([INV:focus-unmount-recovery]) for every host, then delete that branch.
  - Studio cold-SSG hydration reports 2 mismatches at `sync-keychain-status`: `nve-studio-workspace` defaults to `secure-store`, so the native SSG prerender cdylib (`examples/nve-docs-site/src/bin/nve_docs_site/examples.rs`) renders the keychain editor row while the wasm client compiles the `not(secure-store)` branch. Prerender with the client's feature set (or make the keychain row a runtime capability instead of a `cfg`), then re-green suite 8 of `run_e2e.mjs`.
  - C ABI apps (`CAbiAppAdapter`, `nve_export_app!`) expose no async poll entry, so `NveApp::poll_work` tasks (timers, fetches) of dylib-loaded apps never run; in-process `NveAppAdapter` / `DioxusRuntimeApp` and the Web shell poll them through the runtime `WakeBridge`. Add an `NveSurfaceApi` poll slot + wake callback.
  - Four crates carry their own `tests/support/counting_alloc.rs` (`nve-ui` borrows `nve-layout`'s via `#[path]`): extract one shared dev-only test-support crate.

- [ ] **Desktop OS Polish Follow-Ups (Frameless Titlebar Drag / Snap Layouts, Linux D-BusMenu & Live Windows Verification)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), and Direct-FFI native menu bars, context menus & system tray (`packages/modules/desktop-menu`, zero GTK3/`muda`/`tray-icon`, Slice C + Round-1 hardening across all 7 desktop/web hosts, incl. async `g_bus_watch_name` + pure GIO `org.kde.StatusNotifierItem` export on GTK4) are landed; remaining work is optional `com.canonical.dbusmenu` export for Linux SNI tray submenus, custom frameless titlebar drag / Windows 11 Snap Layouts, and live Windows Win32 (`samuel-pc`) + Linux desktop runtime verification.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `nve-router` (`RouterProvider` / `TabRouterProvider`, Mobile Navigation Slice 2) must drain `take_pending_url()` on mount and on `url_received` (bounded to `MAX_PENDING_URLS`), the way `examples/studio-workspace` already does.
  - `hosts/skia-shell` has no inbound OS deep-link source (`NativeLinking::take_pending_url` returns `None`); the Qt and Win32 linking leaves and the Android APK path are not run on macOS (desktop JNI + Robolectric only).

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

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nve-rpc-wire` `89a67c3f` & Slice 2B `nve-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nve::service]` / `#[nve::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nve-ui`, `nve-router`, `nve-host-services` + `nve-clipboard` + `nve-system-env`, Environment `TraitKey`s, unified `nve-sync` / `nve-sync-dioxus` / `nve-sync-web` / `nve-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; next step is wiring live OS host services + opt-in `<NativeView<CameraPreview>>` / `BlurSurface` in Studio.
