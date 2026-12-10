# Backlog

Open roadmap for `native-view-engine`, ordered from active P0/P1 work to Flagship/Vision items. Completed milestones live in [docs/CHANGELOG.md](./CHANGELOG.md); full L0–L4 & clean-slate Tier 1–3 capability coverage lives in [docs/progress.json](./progress.json).

---

## P0 — `v0.1.0` External Registry Bootstrap & Tag Cut ([docs/design/release-pipeline.md](./design/release-pipeline.md) §12)

- [ ] **External registry bootstrap & `v0.1.0-rc.1` → `v0.1.0` launch** (live-audited 2026-12-09):
  - **Done:** GitHub org repos `nativeview/homebrew-tap` & `nativeview/nativeview-swift`, GitHub App `nativeview-release-bot` (`RELEASE_BOT_APP_ID=6059472`, `RELEASE_BOT_PRIVATE_KEY`), tag-protected `release` GitHub Environment (`v*.*.*`), Sonatype Central Portal `io.github.nativeview` + 4096-bit RSA GPG key (`677FCAF1906DA9569AC60A1E8D35A7B423942264`, `MAVEN_CENTRAL_*`, `GPG_*`), npm `@nativeview` org (`NPM_BOOTSTRAP_TOKEN` already removed), pub.dev verified publisher `nativeview.org`, and `v0.1.0-rc.1` published + clean-room smoke-verified across GitHub Release (23 assets + SLSA provenance + CMake `FetchContent`), SwiftPM (`nativeview-swift@0.1.0-rc.1`), Maven Central (33/34; `nativeview-haptics-compose` added post-rc.1 and auto-publishes with `v0.1.0`), crates.io (72/125), npm (16/17 with Sigstore provenance), and pub.dev (29/62).
  - **Manual — crates.io (53 post-rc.1 Wave 1 crates + OIDC):** confirm or renew temporary new-crate burst grant with `help@crates.io` for the 53 new Wave 1 crates (otherwise 5 burst + 1/10 min ≈ 8 h), publish them once with `CRATES_IO_BOOTSTRAP_TOKEN`, enable Trusted Publishing (`nativeview/nativeview`, `release.yml`, environment `release`) on all 125 crates, then delete `CRATES_IO_BOOTSTRAP_TOKEN` (`gh secret delete CRATES_IO_BOOTSTRAP_TOKEN -R nativeview/nativeview --env release`) and revoke it on crates.io.
  - **Manual — npm (`@nativeview/canvas` + OIDC):** first-publish `@nativeview/canvas` (`packages/modules/canvas/js`, HTTP 404) once (`cd packages/modules/canvas/js && npm run build && npm publish --access public --tag next`), bind Trusted Publishing (`nativeview/nativeview`, `release.yml`, `release`) + "Require 2FA and disallow tokens" on `@nativeview/canvas`, and confirm all 16 existing `@nativeview/*` packages have Trusted Publishers bound.
  - **Manual — pub.dev (33 post-rc.1 Wave 1 packages + OIDC):** first-publish the 33 new Wave 1 Dart/Flutter packages locally (`scripts/publish-pub.sh --version 0.1.0-rc.1`; 12 new packages/day limit → 3 days), transfer all 33 to publisher `nativeview.org`, and enable Automated Publishing (`nativeview/nativeview`, tag `v{{version}}`, environment `release`) on all 62 `pub.dev/packages/<pkg>/admin` pages.
  - **Cut `v0.1.0`:** after all 3 manual OIDC/bootstrap steps above are green, run `cargo run --locked -p nativeview-repo-tools -- release bump --version 0.1.0 && cargo run --locked -p nativeview-repo-tools -- release check-versions --version 0.1.0 --strict`, land the version bump, and push signed annotated tag `v0.1.0` (`git tag -s v0.1.0 -m "NativeView v0.1.0" && git push origin v0.1.0`) to run Stages 1–5 (incl. Stage 4e Homebrew tap).

---

## P1 — Direct Typed Render ABI, Interaction Primitives & Host Parity (from [progress.json](./progress.json))

- [ ] **Animation System Pillar 1 Slice 1B — keyframe preset playback (`nativeview-motion`)**: `tw!` `animate-{none,spin,pulse,bounce,ping}` and `TypedStyle::animate_*()` already store `MotionStyleSpec::animation` (`nativeview_style::AnimationPreset`) and reach the registered `MOTION_HOOK`, but nothing plays them yet. Remaining: `Keyframes` / `AnimationSpec` (`nv.res.animations`), `MotionEngine` keyframe stepping on native/Skia, Web `@keyframes` compilation with `prefers-reduced-motion`, and live verification on every host. `nativeview-motion`'s `apply_motion_style` short-circuits on `resolved_specs_eq`, which compares only transitions, so an animation-only change must be added to that diff.

- [ ] **Declarative haptics S7 follow-ups ([docs/design/archive/declarative-haptics.md](./design/archive/declarative-haptics.md))**: S0–S6 + core `ScrollEvent::Snap` + `Scroll::paging` + zero-alloc `HapticTrigger::Snap` firing + all-platform native scroll paging & `NV_SCROLL_EVENT_SNAP` emission (`scroll-physics`, `SurfaceRuntime`, `skia-desktop`, `web` `scrollsnapchange`, Qt Quick/Widgets, GTK4, Windows, Apple AppKit/UIKit/SwiftUI, Android Views/Jetpack Compose, `host-java`/`host-dart`, Flutter, and `NodeHapticExt::haptic_snap`) shipped (`nv.haptic` 1-word 4-trigger table, X1 interceptors, `NodeHapticExt` / `view!` props, `HapticsSpec::{interaction, prepare}`, Apple singleton generator cache, Android `View.performHapticFeedback` + Compose `HapticFeedbackType`, Web `WebTableCaps::DECORATION` + `HapticWebSystem` iOS switch overlay + PWM `nv_policy!`, `Switch` C1, Windows `SimpleHapticsController`, Flutter/Dart). Remaining future item: CSS Haptics `resolve_style` emitter behind `CSS.supports` once a browser ships it.

- [ ] **Examples + Runnable Example Apps for Every Module Across Every Platform**
  - Every capability module under `packages/modules/*` ships colocated runnable examples and platform-native example apps (`packages/modules/<cap>/example/`) covering every platform it supports. All non-control capability modules now ship standalone showcases, all Web showcases are verified live in headless Chrome, and `widgets`, `webview`, and `video` cover all supported platforms (Skia desktop, Web, macOS & iOS Simulator SwiftUI, Android, Flutter; Windows 11 Adaptive Cards for `widgets`).
  - Remaining per-platform showcase gaps:

    | Remaining Platform / Hardware Gap | Modules |
    | :--- | :--- |
    | **Windows standalone showcase** | `app-scene`, `canvas`, `charts`, `clipboard`, `date-text`, `desktop-menu`, `filesystem`, `gauge`, `haptics`, `image`, `linking`, `native-component`, `secure-store`, `shader`, `storage`, `svg`, `system-env`, `text-input` |
    | **Windows / physical webcam hardware** | `camera` |
    | **tvOS / physical Tizen & webOS hardware** | `tv` |
    | **Live assistive tech (VoiceOver / TalkBack / Win32 UIA / AT-SPI)** | `accessibility` |
    | **Complete on all supported platforms** | `adaptive-paint`, `assets`, `gpu-canvas`, `graph-layout`, `icons`, `inspector`, `island`, `layout-yoga`, `media-fit`, `scroll-physics`, `shortcuts`, `video`, `web-element`, `web-html`, `webview`, `widgets` |

- [ ] **Backend slimming (approved plan)**: execute remaining follow-ups of [docs/design/archive/backend-slimming.md](./design/archive/backend-slimming.md) (S2–S6, S7a, and Modular Hosts + Q1=C Closure M0–M6-4b landed: all 13/13 backends extracted and module-free, all 7 optional capability tables extracted into standalone modules, 14 universal core tables locked by `[INV:core-tables-minimal-box-set]`) on the S0 placement guards (`arch-invariants/src/placement/`).
  - `NO_FFI_TARGETS` guard landed in `arch-invariants/src/placement/host_policy.rs` (ratcheted in `growth::RATCHET_TABLES`, verifying zero FFI imports + tracked contract-vector tests for web-safe Dart policy copies).
  - `nv_policy!` follow-ups: close-request keys stay in the scene-fact readers (string vocabulary with `isCloseRequestKey`, guarded by `close_request_guard`), not `nv_policy!` (integer families only).
- [ ] **Tooling: `kache` compiler wrapper** (global `~/.cargo/config.toml` `rustc-wrapper`) stalled one proc-macro compile for 29 min and moved `target/*/incremental` directories mid-build, failing many crates. Local repo scripts (`scripts/lib/cargo.sh` -> `test-affected.sh`, `cargo-affected.sh`, `worktree-setup.sh`, `repo-tool.sh`) now auto-route through `flint +<pinned> --llvm` when `flint` is installed locally (outside CI, bypassing `kache` with APFS CoW store + cross-process slot scheduler; upstream `nextest` & fallback-truncation patches in `Ataraxy-Labs/flint#3` and `#4`). Keep `RUSTC_WRAPPER= CARGO_INCREMENTAL=0` as escape hatch for plain `cargo` invocations until global `kache` is retired or fixed.

- [ ] **Track 1B-2 — Host-Owned `packages/core/runtime` Follow-Ups (Platform Adapters; Slices 1–4 + Apple opt-in native-view & camera adapters landed)**
  - **Android emulator / Compose instrumentation CI**: add real emulator / Compose instrumentation runs in CI (JNI/Robolectric/Compose JVM suites already run in `check-all.sh`).
  - Dart / TS wasm32 `SceneReader`s read the row-index layout in tests only: wire them to a wasm32 `libnv_runtime` publisher once one exists (the browser shell lays out in the DOM and publishes no scene).

- [ ] **Skia renderer: promote hot plugin pictures to GPU textures only if replay is the bottleneck ([INV:plugins-native-skia])**
  - The picture cache is verified and finished (see CHANGELOG). Automated Apple Silicon Metal GPU runs (`cargo bench -p nativeview-bench --features skia-metal --bench skia_gpu`, `SyncCpu::Yes`, `0.0` Rust allocs/frame warm) measure `svg_complex/1024` warm at `1.32 ms` (vs `10.75 ms` cold), `svg_icons64/24` warm at `512.5 µs`, `ui_cards/1k_cards` warm at `4.00 ms`, and `canvas_recorded/stress5k_1024` warm at `7.81 ms` (all under the `8.33 ms` 120 Hz frame budget). Cache a texture per hot node only if a heavier GPU workload confirms replay, not upload or layout, dominates.

- [ ] **Track 3B — Native Host Linkage & Linux Hardware Vulkan QA (Post-Track 1B-2)**
  - Live Windows MSVC `/W4 /WX`, Win32 keyboard/IME/UIA (`nativeview_accessibility_windows.dll` + 27/27 `IUIAutomation` conformance), and Windows NVIDIA GTX 1070 Ti D3D12 + Vulkan Skia parity/context-loss recovery tests are verified; remaining: bind direct-FFI host services (Direct-First Phase 4) across native hosts directly against `libnv_runtime` (zero throwaway C++/JNI/Swift rewrites) and run Linux Vulkan DMA-BUF hardware parity tests on a Linux GPU.

- [ ] **TV, Watch & Spatial Platform Backends — Physical On-Device Tizen/webOS Follow-Ups (`f08be669` landed)**
  - Engine (`nativeview-tv`), backend key interceptor, `nativeview-tv-web` controller, Kitchen Sink `?tv=1` / `#nv-tv-toggle` dogfooding, live injected `navigator.getGamepads()` Chrome CDP E2E, Tizen 6.5 / webOS UA emulation E2E (`tv_gamepad.mjs`), Android TV Activity Back/Gamepad-B forwarding (Robolectric verified), and Apple TV `tvOS` remote/Menu/spatial-focus tests + `AppleTVSimulator` SDK compile checks are landed; remaining: physical on-device Tizen/webOS hardware validation.

- [ ] **Per-Side Borders, Border Styles & Per-Corner Radii**
  - Extend `Visual` (or add a sparse border table to keep `Visual` compact) with independent per-side border widths/colors (`top`/`right`/`bottom`/`left`), non-solid border styles (`dashed`, `dotted`), and independent per-corner radii (`top-left`/`top-right`/`bottom-right`/`bottom-left`) across `TypedStyle`, `tw!`/`class:`, Web CSS, Skia, C++20/GTK4/Qt 6/Windows, Apple AppKit/UIKit/SwiftUI, Android Views/Compose, and Dart/Flutter.

- [ ] **Element Visual Effects & 3D / Skew Transforms**
  - Add element-level CSS `filter` (`blur`, `drop-shadow`, `grayscale`, `brightness`, `saturate`), `mix-blend-mode`, alpha/luminance `mask-image`, `conic-gradient`, arbitrary SVG path `clip-path: path(...)`, and 3D/skew transforms (`skew`, `perspective`, `rotateX`/`rotateY`, `translateZ`, `backface-visibility`) with all-platform host parity.

- [ ] **Cross-Platform Selectable Text (`SelectionArea`)**
  - Wire `Typography::user_select` beyond Web and Apple (`AppKit`/`UIKit`) onto Skia, Android/Compose, GTK4, Qt 6, Windows, and Flutter, and add a cross-paragraph selection controller supporting drag selection across multiple `text {}` nodes, word/line double/triple click, selection highlight rects, touch selection handles, and `Cmd/Ctrl+C` clipboard copy.

- [ ] **Inline Embedded Widgets in Text (`WidgetSpan`) & OpenType Feature Tags**
  - Extend `Typography` and `ParagraphStore` with OpenType `font-feature-settings` (`tnum`, `liga`, `zero`, `ss01`, etc., alongside existing `font_variations`) and inline embedded widget boxes (`Display::InlineBlock` / `WidgetSpan`) flowing inside wrapping text paragraphs across all hosts.

- [ ] **Composable Multi-Touch Gesture Recognizers** — design: [docs/design/composable-gestures.md](./design/composable-gestures.md)
  - Extend `GestureArena` beyond its closed 4-member `CoreRecognizer` (`Tap`, `CapturePan`, `ScrollDrag`, `ContextMenu`) + standalone `PinchTransformRecognizer` with `DoubleTap`, `Swipe`/`Fling`, two-finger `Rotate`, simultaneous vs. exclusive gesture composition, and an extension seam for custom recognizers.
  - Slice 0 shipped (core ABI, engine vocabulary, `GestureEngine` seam on `LaidOutScene`, trackpad stage, host push helpers). Open: Slice 1 (`packages/modules/gestures` recognizers + composition), Slice 2 (`view!` API), Slice 3 (Web), Slice 4 (OS trackpad forwarding in every backend), Slice 5 (showcase + live multi-OS QA).

- [ ] **Layout `subgrid` & Runtime `calc()` / `min()` / `max()` / `clamp()`**
  - Wire CSS `subgrid` and dynamic layout-time math expressions (`calc()`, `min()`, `max()`, `clamp()`) through core `Layout` tables and native Taffy/Yoga layout engines.

---

## P1 — UI & OS Capability Maturity (from [progress.json](./progress.json))

- [ ] **Close-Request Host Follow-Ups ([INV:close-request-single-path] landed across all 9 native hosts + Web; SwiftUI/UIKit/Flutter focus, Tab-trap & modal opener restore parity landed; Win32 / D2D `Overlay.cpp` verified live on Windows)**
  - Native `nv pair` client: the pair server never routes close requests (the paired host owns the scene; the Web client's browser close watchers close natively). A future native pair client needs a wire message carrying the app's `DispatchResult::CLOSE_REQUEST` for the dispatched `EventBatch`, routed client-side through `LaidOutScene::dispatch_routing_close_request`.

- [ ] **Desktop OS Polish Follow-Ups (Linux Wayland Verification, Win32 Acrylic/Mica Backdrop, Frameless Titlebar Drag / Snap Layouts)**
  - Live layout inspector (`3ce3a177`), internal + external OS file drag-and-drop (Slice B), `packages/modules/desktop-menu` v2 (incl. pure-GIO Linux `com.canonical.dbusmenu`, multi-DPI `icon_frames`, screen-space `TrayAnchorRect`, split left/right clicks, Win32 `NOTIFYICON_VERSION_4` + `TaskbarCreated`), and multi-surface `packages/modules/app-scene` (ADR-015, Slices 0–5) are landed and live-verified under Windows MSVC `/W4 /WX`; remaining work is live Linux desktop/Wayland `gtk4-layer-shell` runtime verification, optional Win32 `IDCompositionDevice` premultiplied Acrylic/Mica backdrop in `NvWinHostWindow`, and custom frameless titlebar drag / Windows 11 Snap Layouts.

- [ ] **Deep-Link Delivery Follow-Ups**
  - `hosts/skia-shell` now ships unified opt-in inbound OS deep-link hooks across macOS (`kAEGetURL`), Linux (CLI URI capture + POSIX `AF_UNIX` single-instance IPC listener/forwarder in `linux/core.c`), and Windows (CLI URI capture + Win32 `WM_COPYDATA` `HWND_MESSAGE` listener/forwarder in `windows/core.c`) via `NativeLinking::install_os_deep_link_guard`; remaining work is live off-machine Win32, Linux GIO/desktop, and Android APK runtime verification (macOS live `AF_UNIX` + `kAEGetURL`, desktop JNI + Robolectric, and MinGW-w64/C11 `-Werror` cross-checks verified).

- [ ] **CSS `@container` Query Follow-Ups (size queries, named containers, container-relative units, & zero-ABI-bump native OS-widget visual/transform/typography overrides landed)**
  - The opt-in Yoga engine evaluates neither `@media` nor `@container` (debug builds warn once per engine).
  - Writing modes: `ContainerEnv` treats inline-size as width; it needs logical axes once NV gains vertical writing modes.

- [ ] **Animation System Pillar 2B-core follow-ups (`OVERRIDE_TOP_LAYER_PROMOTE` / `OVERRIDE_CLIP_RECT` plumbing landed in core + compositor + Skia)**
  - `OVERRIDE_CLIP_RECT` reaches the compositor and Skia only: native hosts (Apple, Android Views/Compose, Flutter, GTK, Qt, Windows) need a published per-node clip channel (scene fact or shadowed table) and a mask on the promoted view.
  - Runtime hit-testing keeps promoted nodes inside their in-flow clip and stacking position; switch it to the promoted top-layer scope once flights become interactive (Slice 2C scrubbing).
  - Producers: `nativeview-motion`'s `ProjectionEngine` / `MotionDriver` (Slice 2C) set both bits; Web uses `popover="manual"` + `clip-path: inset(...)` instead.

- [ ] **Deferred OS Capability Modules (Deleted Pure-L0 Stubs)**
  - The remaining 4 pure-L0 stub crates (`audio`, `fonts`, `location`, `sensors`) were deleted in Step 1 Part B because they had zero real OS implementations (`notifications`, `share`, and `web-auth` were re-introduced with real OS APIs in `packages/modules/{notifications,share,web-auth}`). Re-introduce each remaining module only when backed by real OS APIs (`audio`: low-latency SFX, mic capture, background playback with OS Now Playing / `MediaSession` lockscreen controls via CoreAudio/WASAPI/AAudio; `fonts`: CoreText/DirectWrite/Fontconfig; `location` + native Maps view: CoreLocation/FusedLocation + `MKMapView`/MapLibre/Google Maps; `sensors`: CoreMotion/SensorManager) and verified on real targets.

- [ ] **Production OS Capabilities — Permissions, Biometrics, Connectivity, Remote Push, Drag-Out, Printing, Vector Animation & Lifecycle**
  - **Unified `permissions` module**: single cross-platform API to check/request/observe OS permissions (`camera`, `microphone`, `location`, `notifications`, `photos`, `contacts`, `bluetooth`) + `open_app_settings()`, replacing duplicated per-platform permission wiring in `camera` and `notifications`.
  - **Biometrics & Passkeys (`biometrics`)**: Face ID / Touch ID (`LocalAuthentication`), Android `BiometricPrompt`, Windows Hello, Linux `fprintd`/polkit, and native WebAuthn/Passkeys integration alongside `secure-store` and `web-auth`.
  - **Network Reachability (`network`)**: reactive online/offline, Wi-Fi/cellular/ethernet, and metered/constrained connectivity state (`NWPathMonitor`, `ConnectivityManager`, `navigator.onLine`) for offline-first `nativeview-sync` apps.
  - **Remote Push Notifications**: extend `packages/modules/notifications` (currently local-only) with APNs / FCM / Web Push device-token registration, silent background push, and tap-to-deep-link routing into `nativeview-router`.
  - **System Cross-App Drag-Out**: native OS drag source (`NSDraggingSession`, Win32 `DoDragDrop`, Android `startDragAndDrop`, `gtk_drag_source`) with custom drag preview for dragging files, images, and text out of NativeView into external OS apps.
  - **Native Printing & Print Preview**: OS print dialogs and paginated output (`NSPrintOperation`, `UIPrintInteractionController`, Android `PrintManager`, Win32 `PrintDlg`, `window.print()`).
  - **Vector Animation (`lottie` / `rive`)**: designer-authored vector animation playback module across all hosts.
  - **App Lifecycle & Distribution Hooks**: background task scheduling (`BGTaskScheduler` / `WorkManager`), auto-update hooks (Sparkle / WinSparkle / Play In-App Updates), crash/ANR symbolication hooks, and In-App Purchases (StoreKit 2 / Play Billing).

- [ ] **Auto-Measured Dynamic `VirtualList`, Masonry & 2D Slivers**
  - Add automatic post-layout row-height measurement feedback into `VirtualList`'s `FenwickHeightTree` (paired with `ScrollMaintain` so prepends and dynamic height changes never jump without caller-estimated heights), plus horizontal, masonry, and 2D virtualized grid support.

- [ ] **WYSIWYG / Block Rich-Text Editor Primitive**
  - Build an editable rich-text / block editor primitive in `nativeview-ui` supporting inline styled runs, links, mentions, embedded blocks, IME composition across formatted runs, HTML/Markdown clipboard paste, and undo/redo (complementary to source-mode `MarkdownInput`).

- [ ] **Developer Experience — IDE/LSP, Standalone DevTools, Public UI Testing SDK & Starter Templates**
  - **IDE / LSP extension (`view!`, `class:`, `tw!`, `recipe!`)**: language server and VS Code / Zed / Neovim integration reusing `nativeview-style-syntax` for class and semantic-token autocomplete, hover resolved-value previews, inline color swatches, and instant typo diagnostics.
  - **Detached Remote DevTools App**: standalone DevTools UI attaching over WebSocket to any live host (iOS, Android, Desktop, Web) for live `NodeStore` tree + computed style/token editing, reactive `Signal`/`Memo`/`Effect` dependency graph ("why did this re-run?"), frame-time/layout/paint/GPU flamegraphs, texture/font atlas memory diagnostics, and side-by-side internal vs. OS accessibility tree inspection.
  - **Public App-Developer UI Testing SDK (`nv test` / `TestDriver`)**: ergonomic public test driver with semantic queries (`find_by_role`, `find_by_label`, `find_by_text`, `find_by_test_id`), user input actions (`tap`, `double_tap`, `drag`, `scroll`, `type_text`, `press_key`), deterministic virtual clock for `motion` springs and timers, built-in `nativeview_ui::audit` WCAG/a11y assertions, and cross-host golden diffing.
  - **Opinionated `nv new` Starter Templates**: runnable templates for desktop workspace, mobile consumer, and fullstack SSR apps exercising real modules end-to-end.

- [ ] **Native `WebView` & `VideoPlayer` Desktop Runtime QA (Windows / Linux GTK / Qt)**
  - Real adapters are landed in `packages/modules/{webview,video}/{gtk,qt,windows}` (`WebKitGTK 6.0` / `GStreamer 1.0`, `Qt6WebEngineWidgets` / `Qt6MultimediaWidgets`, dynamic `WebView2Loader.dll` / `mfplay.dll` COM) with ASan/UBSan C++20/GTK4/Qt 6/portable-Windows tests and MinGW-w64 GCC 16 `-Wall -Wextra -Werror` cross-compilation (`6bf4f7e2a`, `e1fc32a5b`). Remaining work is live runtime execution on a Linux desktop with `webkitgtk-6.0`/`gstreamer-1.0`/`Qt6WebEngineWidgets`/`Qt6MultimediaWidgets` installed and on Windows (`samuel-pc`) with live Edge WebView2 / Media Foundation runtimes.

- [ ] **Foreign Framework `<Island>` Compositor Runtime**
  - Spec-only `packages/core/interop/src/handoff.rs` was deleted in Step 1 Part B because zero runtime mounting existed. Design and build real native view-hierarchy and GPU texture handoff (`IOSurface`/`AHardwareBuffer`/`DXGI`/`DMA-BUF`) only when an end-to-end host compositor requires it.

---

## Postponed / Long-Horizon

- [ ] **Cross-Platform Camera — Live Hardware QA & Post-Slice-5 Follow-Ups (Slices 0–5 Implementation Landed)**
  - Plan: [docs/design/archive/camera.md](./design/archive/camera.md). Slices 0–5 implementation (consolidated L4 `camera.nv.rs` spec + `CAMERA_POLICY`, Skia Metal `P010`/D3D12/Vulkan external-texture importers & CPU `P010`/`Yuv420_888` decode, Apple/Web L4, Android CameraX `1.5.3` + `-Xcheck:jni`, pure-Dart `camera/dart` + Flutter `TextureLayer`/`camera/flutter`, Windows MF/D3D11 pure-C11 core, and Linux PipeWire/Portal/V4L2 pure-C11 core) is landed (see [CHANGELOG.md](./CHANGELOG.md)).
  - **Windows physical webcam QA (`samuel-pc`)**: MSVC `/W4 /WX` build (`-DNV_ENABLE_CAMERA=ON`, `camera_test` + `camera_c11_wire_test` + `camera_win_logic_test`) is verified live; remaining: D3D12 shared NT handle importer + real physical webcam capture/recording/3A/disk-full QA once a webcam is attached.
  - **Native Linux CI & hardware QA**: run live PipeWire (`org.freedesktop.portal.Camera` + `SPA_DATA_DmaBuf` modifier negotiation) and V4L2 (`VIDIOC_EXPBUF`) CI + real webcam QA with Vulkan DMA-BUF import across `skia-shell`, `gtk-shell`, and `qt-shell`.
  - **Physical mobile device QA**: run on-device camera matrix across physical iOS (ProRAW/HDR10 `P010`/HEVC Main10/multi-cam/thermal/interruption) and physical Android devices spanning `LEGACY`, `LIMITED`, `FULL`, and `LEVEL_3` hardware levels (CameraX `1.5.3`, `AHardwareBuffer`→Vulkan, Flutter `SurfaceProducer`).
  - **Preview geometry / orientation follow-up (optional)**: add a `stream_config_changed` event (or `RotationCoordinator` surface-geometry notification) if dynamic sensor/preview aspect-ratio and rotation transitions need push updates to host preview surfaces beyond current layout/table state.

- [ ] **Cross-Platform `<ShaderView>` / Portable Shader Effects (`packages/modules/shader` — All Platform Leaves & Standalone Showcase Landed)**
  - Core spec (`nativeview-shader`: `nv.shader` `NvTable`, `nv.res.shader_uniforms` `xxh64`-sorted `FlatResource` with 0-alloc `ShaderUniformsView`, `nv.res.shader_source` validated multi-target bundle, single-source `SHADER_POLICY`, 5 built-in presets lowered to SkSL/GLSL ES 3.00/WGSL/MSL + 0-alloc CPU reference `eval_preset_rgba`), Skia (`SkRuntimeEffect`), Web (WebGL2/Canvas2D/SSR), Apple (Metal GPU + SwiftUI + ObjC++ `PaintComponent`), Android 13+ (`RuntimeShader` AGSL + Compose `ShaderBrush`), Dart/Flutter (`NvShaderTablePainter`), C++20/GTK4/Qt 6/Windows D2D leaves, standalone Skia desktop + Web showcase example, and all 30 Wave 3.50 adversarial review fixes are landed with zero core/backend coupling.
  - **Remaining follow-ups**: optional build-time `naga` compiler integration (plus `qsb`/D3D12 custom GPU shaders if needed beyond the current Qt/D2D leaves); live Windows Direct2D (`packages/modules/shader/windows` + `windows-shell`) and live headless-Chrome WebGL2 tests (all 5 presets, custom GLSL ES 3.00 + uniform binding, invalid-GLSL fallback/recovery, and CPU-reference parity) are verified.
  - **Build-time path (default candidate)**: pure-Rust `naga` (already `wasm32`-clean with WGSL, GLSL ES 3.00, SPIR-V, MSL, HLSL) plus a small SkSL/AGSL backend for `nv codegen` / proc-macro emission, paired with Skia's persistent pipeline cache (`fPersistentCache`) or Graphite precompile.
  - **Runtime / SDUI / Studio node-graph path (watch list)**: re-evaluate [Shokado](https://shokado.org/) (zero-dep MIT C structured-SSA IR, untrusted-input sandbox, runtime linking, CPU VM for headless tests, direct SPIR-V/AIR/DXIL without LLVM/DXC) if we add wire-delivered SDUI shaders or a Studio visual shader graph — would require WGSL, GLSL ES 3.00, SkSL/AGSL, and broader DXIL/Metal coverage (either upstreamed or contributed).

- [ ] **Native Enriched Markdown Renderer & Rich-Text Input (`enriched-markdown` Bar)**
  - Reference benchmark: [software-mansion/enriched-markdown](https://github.com/software-mansion/enriched-markdown) (MIT, native text rendering & rich-text editing with Markdown output, zero WebViews). NV already has full CommonMark/GFM/MDX parsing, incremental `StreamingMarkdownParser` (`O(tail)` per chunk, immutable committed prefix, speculative inline closing, `finish()` bit-exact parity), and `limn-hl` zero-copy streaming syntax highlighting (`each_highlight_token`) in `nativeview-mdx` (`L3`), docs-oriented renderers in `nativeview-docs`, and engine-level inline rich-text paragraphs (`NvParagraphSpan`) + native selectable text; this covers promoting and extending them into first-class reusable app primitives (standalone opt-in module / `nativeview-ui` surface, zero core/backend coupling).
  - **Read-only `<MarkdownView>` (landed in `nativeview-docs`)**: standalone `MarkdownView`, thread-safe incremental `StreamingMarkdownView` + `StreamingMarkdownHandle` (wired to `StreamingMarkdownParser` for zero-churn tail-only LLM streaming), `MarkdownCallbacks` (`on_link`, `on_link_context_menu` with `(href, label, x, y)` on links/autolinks/heading anchors, `on_copy_code`, `custom_block` override), explicit `LayoutDirection` RTL support, and Dynamic Type (`text_scale` / `scaled_control_px`) scaling are landed on the shared `BlocksView`/`InlinesView`/`HighlightedCodeView` renderer without requiring a `DocsShell`.
  - **Rich-text `<MarkdownInput>` (all platforms landed across `nativeview-text-input`, `nativeview-ui`, `nativeview-docs`)**: native zero-WebView `MarkdownInput` (`Write`/`Split`/`Preview` modes over `nativeview-ui::TextInput` + `MarkdownView`), UTF-8-safe inline/block formatting (`apply_markdown_format`), `Cmd/Ctrl+B/I/E/K/Z/Shift+Z/Y` shortcuts, bounded `MarkdownEditorHistory` Undo/Redo, live `@mention` completion pills, and zero-allocation `TextInputSpans` (`nv.res.text_input_spans`) inline Markdown syntax highlighting (`highlight_markdown_spans`) are landed across Skia, Web, C++20/GTK4/Qt 6/Windows, Apple AppKit/UIKit/SwiftUI, Android Views/Jetpack Compose, and pure Dart/Flutter (with single-source `TEXT_INPUT_SPANS_POLICY` and all 24 adversarial review findings closed).
  - **Opt-in heavy add-ons** (separate feature/crates so apps not using them pay zero binary size): block & inline **LaTeX math** (`nativeview-math` pure-Rust TeX parser, spoken-text accessibility labels, box/SVG layout, and `MathView` wired into `nativeview-mdx` `Block::Math`/`Inline::Math` and `nativeview-docs` behind the opt-in `math` feature) and the pluggable `CodeHighlighter` seam (`LimnHighlighter`, `highlight_code_with`, `highlight_lines_from_tokens`, `MarkdownCallbacks::with_code_highlighter`) are landed; remaining optional add-on is a concrete **tree-sitter** AST/semantic `CodeHighlighter` crate for fenced code blocks (beyond `nativeview-mdx`'s lightweight `limn-hl` lexical highlighter).

- [ ] **Layout Specialization & AOT Style Packing — Tier 2 (`PackedStyle` & Virtualization, Profile-Gated; Tier 1 `StyleView`/containment/`changed_rects`/Skia+Runtime O(changed) resync & Tier 2 `SIMPLE_FLEX_1D` zero-alloc kernel landed)**
  - Gate on real profiles showing `view!` style authoring (not text shaping or GPU rasterization) as the next bottleneck.
  - **AOT `const` `PackedStyle` + `Theme`-cached `Rc` presets**: `const fn` builder emitting `&'static [u32]` `RowPatch` words (`IntoAttributeValue` with zero `Rc` alloc, O(1) `ptr_eq` skip, single `apply_row_patch`), paired with `Theme`-cached presets for `nativeview-ui` (where ~26% of styles are theme-token-only vs ~40–48% pure literals in apps).
  - **Virtualization & niche SIMD kernels**: list/grid virtualization so offscreen rows skip layout entirely; avoid general per-component machine-code AOT layout (49% of UI nodes are dynamic text leaves, L1i thrashing, breaks Tier-1 `RowPatch` hot reload & `NV02`/`cdylib` ABI).

- [ ] **React Native GPUI & Loom Interop (`streetwriters/react-native-gpui` & `streetwriters/Loom`)**
  - Desktop React Native interop with [streetwriters/react-native-gpui](https://github.com/streetwriters/react-native-gpui) (macOS/Windows/Linux desktop RN rendered on Zed's Rust GPUI) and [streetwriters/Loom](https://github.com/streetwriters/Loom) (Streetwriters' C++ React Native renderer). Keep Loom strictly as an external host renderer we export into — never adopt Loom's C++ shadow tree inside NV core (ADR-004, ADR-008, `[INV:single-scene-abi]`, `[INV:core-zero-native-cxx]`).
  - **Model A island export (`nv codegen export`)**: extend `ExportTarget` / `ExportRnOutput` (`packages/core/codegen`) with a desktop `react-native-gpui` + Loom host target that mounts `nv_runtime::SurfaceRuntime` over `SceneReadGuard` + `NvBinValue` props/events and bridges `NV_IFACE_LAYOUT` (`measure_surface` / `on_intrinsic_size_invalidated`) into Loom's C++ leaf measurement/registration API. Isolate the GPUI adapter crate from the default workspace `Cargo.lock` so `react-native-gpui`'s `GPUI_PIN.md` git pin cannot churn core builds; prefer painting `NvSceneView` slabs directly with GPUI primitives over an offscreen Skia texture blit to avoid GPU context/drop-order conflicts and preserve foreign child-slot interleaving.
  - **Desktop TurboModule & host-component import (`nv codegen import-rn`)**: emit Rust/C++ adapters for `react-native-gpui` TurboModules (`react-native-gpui-modules`) without booting Hermes/JS, and wire `nv.native_component` slot factories when hosted inside `react-native-gpui`.
  - **Optional standalone GPUI backend (demand-gated)**: evaluate a standalone `StoreBackend` / `NvSceneView` GPUI host only if a real user workload justifies full all-platform module-leaf parity (`canvas`, `svg`, `charts`, `blur`, `video`, `text-input`, `inspector`, `gpu-canvas`) and `Placement-Growth` approval.
  - **Pre-design upstream inspection (completed)**: inspected `streetwriters/Loom` (`0.89.0-rc.4`, alpha, MIT: Android & iOS first-class, desktop via `GpuiLoomHost` macOS-only so far, consumes stock Fabric `ComponentDescriptorRegistry` via `LoomCompatNode`, Itanium-RTTI `isPlainCodegenComponent` caveat on MSVC) and `streetwriters/react-native-gpui` (`0.87.0-alpha.6`, git-only `gpui-fast` fork, Rust 1.98+ MSRV; forbids `measured: true` + `container: true` together so foreign RN child-slot islands use `NativeRoot` + `NativeSlot`; pure-Rust `rn-gpui-module` depends only on `futures` with zero Hermes/C++/`gpui-fast`, unlocking ~18 desktop OS TurboModules). Confirmed standalone GPUI backend stays strictly demand-gated due to upstream alpha churn, unverified Windows/Linux Loom builds, and full module-leaf parity cost.

- [ ] **GPU Renderer Evolution — Skia PSO Warmup & Pure-Rust `wgpu` / Vello Evaluation**
  - Add startup Skia shader/PSO warmup and persistent pipeline caching to eliminate first-frame Metal/Vulkan/DX12 hitches, and evaluate a pure-Rust GPU backend (`wgpu` / Vello) long-term for smaller binaries and zero C++ toolchain friction.

- [ ] **Web WASM Bundle Size & Route-Level Code Splitting**
  - Add automated WASM bundle-size budgets in `nv build --target web` along with route-level lazy chunking and streaming SSR island hydration splitting so large web apps keep initial downloads small.

---

## Flagship / Vision (Remaining Work Only)

- [ ] **Fullstack Server↔Client DX — Slice 3 (Slice 2A `nativeview-rpc-wire` `89a67c3f` & Slice 2B `nativeview-http-wasip2` `ff1e7bf5` landed)**
  - **Slice 3 — Multi-Language Client Codegen & Ergonomic Macros (Demand-Driven)**: Add optional `#[nv::service]` / `#[nv::query]` sugar only where real app usage proves clear ergonomic wins over `procedures!`, and emit typed Swift/Kotlin/Dart/TypeScript CBOR RPC clients from shared procedure descriptors if polyglot hosts need direct server calls.

- [ ] **Flagship Local-First Workspace & Messaging App (`examples/studio-workspace`)**
  - Core modules (`nativeview-ui`, `nativeview-router`, `nativeview-host-services` + `nativeview-clipboard` + `nativeview-system-env` + `nativeview-filesystem` + `nativeview-secure-store`, opt-in `blur` `BlurSurfaceCard` + `camera` `CameraHuddleStage` Direct-FFI leaves, Environment `TraitKey`s, unified `nativeview-sync` / `nativeview-sync-view` / `nativeview-sync-web` / `nativeview-studio-sync-server` 3-tier multiplayer with live remote cursors and 0-JS HTTP/2 DSD, 100k Fenwick stream, Docs editor, Meta Workbench, binary `WorkspaceState` v4 + `StateFile`) and live `/examples/studio/` GitHub Pages deploy are landed; remaining follow-up is live physical-webcam / OS-blur visual QA across macOS/iOS/Android/Windows hosts.
