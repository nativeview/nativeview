# Host conformance: one spec, generated per-host runners

**Design doc** [INV:host-conformance-single-source]. Baseline: `origin/main` @ `7a95faa72`. Per-case audit: [host-conformance-audit.md](host-conformance-audit.md).

## 0. TL;DR

- `hosts/` is mostly hand-written tests (~36k lines). The same scenarios (frames, hit-test, press dispatch, a11y roles, paint probes, components, menus) are re-written per host in Rust, ObjC++, C++, Java and Kotlin, and they drift.
- **Fix:** one Rust spec (`packages/tools/host-conformance`, `nativeview-host-conformance`). A case is a scene built with the production `NodeStore` → `NV02` frames, then steps (deliver frame, click, key) and expected observations. Geometry (frames, hits) is computed by the reference (`LaidOutScene` + Taffy + `HeuristicTextMeasurer`, the runtime's default); behaviour (events, roles, labels, colours) is declared once.
- `nv codegen abi` renders the cases plus one probe interface per language (`*.generated.*`, gitignored). Each host implements the probe once in its test target and calls the generated runner, which iterates the whole case list. Rust hosts use the crate directly.
- Skips are data: `(host, case, reason)` in the Rust spec. The runner counts `ran + skipped == cases`; [INV:host-conformance-single-source] fails when a host has no runner, a runner filters cases, or a skip has no reason.

## 1. Audit (category matrix)

Every test case of every host was listed and classified (101 files, 798 cases; per case in the [audit](host-conformance-audit.md)):

- **a**: cross-platform behaviour expressible as scene-in → observable-out (a11y tree, layout frames, hit-test, event dispatch, menu structure, paint/pixel probes, component output).
- **b**: genuinely platform-specific (JNI lifetime, OS dylib loaders, one OS's HiDPI, Qt Quick / GTK widget internals, OS window managers, DOM/CSS specifics).

| Host | a | b | Test lines |
|---|---:|---:|---:|
| android-shell (JVM JNI) | 60 | 52 | 3,443 |
| gtk-shell | 34 | 23 | 4,191 |
| macos-shell | 108 | 62 | 7,013 |
| qt-shell | 61 | 38 | 7,252 |
| skia-shell | 34 | 17 | 6,907 |
| web-shell | 141 | 99 | 11,047 (incl. e2e) |
| windows-shell | 50 | 19 | 4,560 |
| **Total** | **488** | **310** | |

Per family (a/b, columns android, gtk, macos, qt, skia, web, windows):

| Family | android | gtk | macos | qt | skia | web | windows |
|---|---|---|---|---|---|---|---|
| input | 5/1 | 5/0 | 1/1 | 4/0 | 3/0 | 28/6 | 7/0 |
| direct_modules | 17/0 | 0/0 | 25/2 | 0/0 | 1/1 | 7/0 | 1/2 |
| top_layer | 0/0 | 2/0 | 8/1 | 4/0 | 7/0 | 25/3 | 2/0 |
| components | 2/0 | 5/1 | 8/0 | 9/1 | 2/0 | 11/0 | 5/0 |
| layout | 4/1 | 1/0 | 7/0 | 1/0 | 0/0 | 25/0 | 1/0 |
| desktop_menu | 0/0 | 5/3 | 13/4 | 7/6 | 0/0 | 0/1 | 6/3 |
| app_scene | 7/0 | 2/2 | 9/6 | 2/0 | 3/0 | 5/0 | 1/0 |
| paint_pixels | 0/0 | 4/0 | 2/0 | 7/4 | 2/1 | 1/3 | 7/1 |
| pairing | 11/0 | 1/0 | 2/0 | 1/0 | 0/0 | 3/0 | 2/0 |
| a11y | 1/0 | 1/1 | 1/0 | 6/0 | 7/0 | 4/0 | 0/1 |
| svg | 0/0 | 1/3 | 4/1 | 5/0 | 0/0 | 4/1 | 4/1 |
| hit_test | 2/0 | 0/0 | 8/0 | 1/0 | 1/0 | 2/1 | 2/0 |
| canvas | 2/0 | 1/1 | 4/0 | 3/0 | 0/0 | 1/0 | 3/0 |
| text | 1/0 | 1/0 | 8/4 | 1/0 | 0/0 | 1/0 | 2/1 |
| scroll | 1/0 | 1/0 | 2/0 | 2/0 | 1/0 | 3/2 | 2/0 |
| drag_drop | 0/0 | 1/0 | 2/2 | 1/0 | 0/0 | 7/0 | 1/0 |
| os_modules | 1/0 | 3/2 | 1/1 | 3/2 | 1/1 | 1/6 | 0/1 |
| inspector | 0/0 | 0/0 | 0/0 | 0/0 | 2/1 | 8/3 | 0/0 |
| media_image | 0/0 | 0/0 | 2/0 | 3/0 | 0/0 | 0/7 | 3/1 |
| lifecycle | 5/9 | 0/3 | 1/5 | 1/6 | 1/3 | 4/6 | 1/2 |
| window_manager, hot_reload_dylib, jni_ffi, native_views, hidpi, web_dom, other | 1/41 | 0/10 | 0/35 | 0/19 | 3/10 | 1/60 | 0/8 |

Caveats, from reading the cases rather than the labels:

- "a" is an upper bound. Many "a" cases assert through a toolkit observable that has no counterpart elsewhere (GTK `request_width`, Qt `QAccessible` relations). They migrate only once the probe exposes the observation; until then they stay.
- Web e2e "a" cases are DOM-driven (CDP). They join through the web probe (§4.5), not by deleting `run.mjs` wholesale.
- Direct-module and desktop-menu cases need module probes (§5, phase 3); the first phase covers the core scene probe.

## 2. Case model

```text
Case { name, viewport (w, h), frames: [NV02 bytes], steps: [Step] }
Step = Frame(i)                          deliver frame i (keyframe, then deltas)
     | ExpectFrame { node, rect }        computed: reference layout (surface DIPs, ±1 tolerance)
     | ExpectAbsent { node }             computed: removed or display:none (no native object / no frame)
     | ExpectHit { x, y, node }          computed: reference hit_test (event targets)
     | Click { x, y }                    primary down + up at a surface point (native path where the host has one)
     | Key { node, key }                 key down + up on a node
     | ExpectEvents [(node, event)]      declared: interaction events the app received since the last check
     | ExpectA11y { node, role, label }  declared: generated role vocabulary (AriaRole names)
     | ExpectA11yChecked { node, checked } declared: tri-state checked/toggled state (AriaTriState)
     | ExpectA11yValue { node, value }   declared: accessible numeric value (aria-valuenow, ±0.01)
     | ExpectPixel { x, y, rgba }        declared: opaque colour at a surface point (±tolerance)
     | Focus { node }                    moves native focus to `node` without synthesizing a key press
     | ExpectFocus { node }              declared: currently focused node (`0`: none)
     | ExpectCloseEvents [node]          declared: custom `"close"` events received since last check
     | Scroll { node, dx, dy }           scrolls container `node` by `(dx, dy)` DIPs (clamped natively)
     | ExpectScrollOffset { node, x, y } computed: reference-clamped scroll offset (±1 DIP tolerance)
```

- **Inputs only, verdicts computed where a reference exists** (the top-layer vector pattern, [INV:top-layer-policy-conformance]): frames and hits come from `LaidOutScene` over the case's own store. Events, roles and colours are declared, because their reference is the behaviour under test.
- **Text-independent geometry.** Hosts install OS text measurers; frames of text-sized nodes would differ by font. Cases size every node they assert on explicitly; text nodes are asserted through `ExpectA11y` label and `ExpectEvents`, never through intrinsic size.
- **Probe surface** (one interface per language, generated): `load(frame)`, `frame(node) -> rect?`, `hit(x, y) -> node`, `click(x, y)`, `key(node, key)`, `events() -> [(node, event)]` (drained), `a11y(node) -> (role, label, checked?, value_now?)?`, `pixel(x, y) -> rgba?`, `focus(node)`, `focused() -> node`, `take_close_events() -> [node]`, `scroll(node, dx, dy)`, `scroll_offset(node) -> (x, y)?`. `?` = the host cannot observe it; returning "unsupported" without a listed skip fails the case.
- **Skips:** `SKIPS: &[Skip { host, case, reason }]` in the spec, rendered into the generated data. A skip with an empty or < 24-character reason, or naming an unknown case or host, fails codegen.

## 3. Where code lives

| Piece | Location | Why |
|---|---|---|
| Spec + reference evaluation + Rust `Probe` trait + runner | `packages/tools/host-conformance` (`nativeview-host-conformance`, dev tooling) | test tooling (class d of [backend-slimming](archive/backend-slimming.md)); core and backends never depend on it |
| Render to per-language data + probe interface + runner loop | `nativeview-codegen` templates `c/host_conformance.hpp`, `java/HostConformance.java`; xtask `codegen/host_conformance.rs` evaluates | `nv codegen abi` single source [INV:generated-files-hygiene] |
| C++ replay app (serves the case frames, records events) | `ScriptedApp` in `packages/core/host-cxx/tests/support` (shared by GTK, Qt, Windows, macOS) | one copy for every C++ host |
| Probe implementation | each host's **test target** (`hosts/<h>/tests/*_conformance_test.*`, skia-shell `src/window/conformance_tests.rs`) | probe glue is test code: no `BACKEND_SUBMODULES` growth |

## 4. Per-host probes

| Probe | skia-shell | macOS | GTK | Qt Widgets | Windows | Android Views (Robolectric) | Web (Chrome CDP) |
|---|---|---|---|---|---|---|---|
| load | `DesktopApp` replay | `attachInterface` + ScriptedApp | `attach_interface` | `attach_interface` | `attach_interface` + `ScriptedApp` (`NvWinHostWindow`) | `NvAndroidViewSurface` + packed `SurfaceRuntime` frames | `StoreWireReplica<WebBackend>` (WASM) |
| frame | `layout_of` (none for `display: contents`) | `nativeViewForNodeId` → root coords | `gtk_widget_compute_bounds` | `QWidget::mapTo` | `NvWinVisualTree::frame_of` | `NvSceneRenderer::viewOf` → surface coords | `getBoundingClientRect` |
| hit | scene `hit_test_painted` | `NSView hitTest:` → `nodeIdForNativeView` | `gtk_widget_pick` → node | `QWidget::childAt` → node | `NvWinHost::hit_test` | view tree hit-test respecting `clipsOverflow` | `elementFromPoint` |
| click | `handle_click_logical` | `NSApp sendEvent:` mouse down/up | `press_top_layer` + `simulate_press` on picked widget | `QTest` mouse press/release | `NvWinHost::pointer` (DOWN + UP) | `surface.dispatchTouchEvent` (`ACTION_DOWN` + `ACTION_UP`) | CDP `Input.dispatchMouseEvent` |
| key / focus | `handle_keyboard_input` / `focus_node` | `NSApp`/`NSWindow sendEvent:` key down/up + `firstResponder` | `handle_gdk_key` + `set_focused_node` | `QApplication::sendEvent` + `focusWidget` | `NvWinHost::dispatch_key` + `set_focused_node` / `focused_node` | `surface.dispatchKeyEvent` + `findFocus()` | CDP `Input.dispatchKeyEvent` + `document.activeElement` |
| a11y | AccessKit (`role`, `label`, `toggled`, `numeric_value`) | `NSAccessibility` (`role`/`subrole`, `label`, `value`) | `accessibility_info_for_node_id` (`role`, `label`, `checked`, `value_now`) | `QAccessibleInterface` (`role`, `Name`, `state`, `ValueInterface`) | live `IUIAutomation` (`ElementFromHandle`, `GetRuntimeId`, `Toggle`/`SelectionItem`/`RangeValue`) | `AccessibilityNodeInfo` (`className`, `contentDescription`, `isChecked`, `rangeInfo`) | CDP `Accessibility.getPartialAXTree` (`role`, `name`, `checked`, `valuenow`) |
| pixel | CPU raster | `cacheDisplayInRect` sRGB bitmap | `gtk_widget_paintable_new` → Cairo | `QWidget::render` | Direct2D `Offscreen` BGRA8 bitmap | Robolectric `@GraphicsMode(NATIVE)` Skia `Bitmap` | CDP `Page.captureScreenshot` (1x1 clip) |
| scroll | `apply_scroll_delta` / `scroll_offset` | `NSClipView scrollToPoint:` | `GtkAdjustment` h/v | `QScrollArea` h/v scrollbars | `NvWinHost::wheel_at` / `scroll_x`/`scroll_y` | `View.scrollTo` / `scrollX`/`scrollY` | `Element.scrollBy` / `scrollLeft`/`scrollTop` |

### 4.5 Web

The web probe (`hosts/web-shell/e2e/conformance.mjs`) runs live inside headless Chrome via CDP against `StoreWireReplica<WebBackend>` (all 27 cases, 0 skips). Web-shell's DOM e2e suite retains browser- and app-specific integration tests.

## 5. Phases

1. **Framework + skia-shell** (runs locally): crate, codegen, C++ / Java renders compiled by their suites, skia-shell runner; migrate skia-shell duplicates.
2. **macOS, GTK, Qt, Windows, Android JVM** runners; migrate their duplicates per host (one commit each).
3. **Module probes** (landed, opt-in `feature = "pack-probes"`, strictly outside zero-module backend conformance):
   - **Pack scene/paint probes (`pack_cases()`, 5/5, 0 skips across all 6 live hosts: `skia-shell`, `macos`, `gtk`, `qt`, `android-jvm`, `web`)**: optional-module `PaintComponent` rendering and live `FlatResource` deltas (`charts`, `gauge`, `canvas`, `svg`, `shader`), guarded by `every_pack_conformance_runner_runs_the_whole_pack_list`.
   - **Direct-FFI & `desktop-menu` probes (`run_direct_pack` / `pack_direct_conformance.generated.hpp`, 5/5, 0 skips across all 4 desktop hosts: `skia-shell`, `macos`, `gtk`, `qt`)**: canonical `desktop-menu` tree dump, live item patch, and invalid-DAG rejection plus `clipboard`, `filesystem`, `linking`, and `system-env` Direct-FFI contracts, guarded by `every_direct_pack_conformance_runner_runs_the_whole_direct_suite` (`macos`, `gtk`, and `qt` exercise their live native menu and clipboard cores on the main thread; `skia-shell`'s `cargo test` worker-thread probe uses `MemoryDesktopMenu` inside `DesktopMenuService` and `MemoryClipboard` off macOS while exercising live `NativeClipboard`, `NativeFilesystem`, `NativeLinking`, and `NativeSystemEnv`).
4. **Web** probe in `web-e2e` (landed: 27/27 core + 5/5 pack, 0 skips).

## 6. Migration map (old test → case)

Every deleted assertion maps to a case here; a row without a case keeps its test.

| Host | Old test (deleted or trimmed) | Case(s) | Notes |
|---|---|---|---|
| skia-shell | `src/window/tests.rs` `hit_test_click_dispatches_press_and_rerenders_pixels` (deleted) | `input/click_press`, `paint/solid_backgrounds` | click outside → nothing, click → `Press`, button pixel before and after the app's next frame; strengthened: repeated presses, a non-pressable box, the same checks on every host |
| all 7 live hosts (`skia-shell`, `macos`, `gtk`, `qt`, `windows`, `android-jvm`, `web`) | per-host basic popover light-dismiss, modal Escape close-request + opener focus restoration, and vertical scroll clamping / overflow-clipping smoke assertions | `top_layer/popover_light_dismiss`, `top_layer/modal_escape_and_focus`, `scroll/vertical_offset_and_clip` | single-sourced across all 7 live hosts with 0 skips; host-specific suites retain toolkit-unique tests (AppKit scrim/NSView keep-alive, Win32 D2D scrim/UIA/HWND hooks, Android multi-touch/TalkBack, Skia AccessKit/scroll-physics, Web DOM/CDP invariants) |
| macos-shell | `tests/top_layer.mm` `test_modal_focus_contract` (trimmed to `test_field_editor_modal_focus`) | `top_layer/nested_modal_focus_contract` | generic nested modal / popover / removed-opener focus contract + Tab traversal + LIFO Escape ordering now single-sourced across all 7 live hosts; `top_layer.mm::test_field_editor_modal_focus` retains live AppKit `NSTextField` field-editor (`NSText` delegate) nested-modal & removed-opener focus recovery |
| gtk-shell | `tests/top_layer.cpp` `test_modal_focus_contract` (deleted) | `top_layer/nested_modal_focus_contract` | same nested modal / popover / removed-opener focus contract; `test_top_layer_contract` retains GTK-unique inertness, scrim, and keep-alive widget assertions |
| qt-shell | `tests/widget_top_layer.cpp` `test_widget_modal_focus_contract` (deleted) | `top_layer/nested_modal_focus_contract` | same nested modal / popover / removed-opener focus contract; `test_widget_top_layer_contract` retains Qt-unique `QWidget` reparenting, `QAccessible`, and `QLineEdit` keep-alive assertions |
| android-jvm | `NvSceneRendererTest.kt` `overlayFocusContractHandlesNestedModalsPopoverInsideModalAndRemovedOpener` (deleted) | `top_layer/nested_modal_focus_contract` | same nested modal / popover / removed-opener focus contract; `NvSceneRendererTest` retains Android-unique epoch isolation, multi-touch scrim, and TalkBack assertions |
| all 7 live hosts (`skia-shell`, `macos`, `gtk`, `qt`, `windows`, `android-jvm`, `web`) | expanded cross-host coverage: flex-grow/percent delta, horizontal scroll clamping/clipping, dynamic overflow hit/paint clipping, `display: contents` passthrough, opacity blending, border + child stacking swap, rounded overflow clipping, `@container` layout reflow, stacked popover light-dismiss, and core `Switch`/`Radio`/progress interactive controls | `layout/flex_grow_and_percent_delta`, `scroll/horizontal_offset_and_clip`, `hit/overflow_hidden_clip`, `hit/display_contents_passthrough`, `paint/opacity_blending`, `paint/border_and_child_stacking`, `paint/rounded_overflow_clip`, `responsive/container_query_layout_reflow`, `top_layer/stacked_popover_light_dismiss`, `components/interactive_controls_a11y_and_paint`, `components/progress_bar_value_and_paint` | 27/27 0-skip live conformance across all 7 hosts (`PENDING_RUNNER_CEILING = 0`; also runs cleanly under `-DNV_MODULES=""` on GTK4/Qt6/Windows and module-free `packages/backends/android`); exposed and fixed Android `BoxFrameLayout` rounded overflow clipping, GTK4 `NvGtkPaintFixed` overflowing-child size inflation, Apple `Switch`/`Radio` accessibility roles, and Windows `NvWinHost::set_focused_node` unconditional runtime focus dispatch |

## 7. [INV:host-conformance-single-source]

`packages/tools/arch-invariants/tests/suite/host_conformance.rs` (a module of the single `suite` test target, registered in `tests/suite/main.rs`):

1. Every host in `nativeview_host_conformance::HOSTS` has exactly one runner file, which calls the generated runner with its own host id.
2. No runner filters cases: it never indexes or names a case; skips exist only in `SKIPS`.
3. Every skip names a known host and case and carries a reason of ≥ 24 characters.
4. Each runner asserts the runner's report (`ran + skipped == cases`, `failed == 0`).
5. Every case named in §6 exists in the spec.
