# TUI Render Target — Codebase Integration Map

Date: 2026-12-11. All paths relative to the repository root. "Skia-free" = no `skia_safe` / `CosmicTextEngine` / `crate::gpu` use.

> **Plan overrides:** [Design Decisions #1, #2, #3, #5, #7, and #8](../README.md#3-decisions) adopt thin vertical slice first (deferring `RetainedBackend` / `RetainedSession` extraction until TUI runs live, keeping only `CompositorFrameHook` and `HotReloadClient` `client_kind` up-front), U1 point layout (rejecting U2), own terminal I/O on `vtparse 0.7` (rejecting `crossterm`), `tiny-skia 0.12` only (rejecting Skia CPU), `StoreBackend` + `CompositorScene` over `LaidOutScene<L>` directly (rejecting `HeadlessBackend`, `SurfaceRuntime`, and a big session crate), and `EditHandler` in `nativeview-layout` (avoiding a cycle with `nativeview-engine`).

---

## 1. Backend Contract

### 1.1 `StoreBackend` (`packages/core/engine/src/store_backend.rs:28`)

| Method | Required | Notes |
| :--- | :--- | :--- |
| `name()` | Yes | `"headless"`, `"skia"`, `"web"` -> `"tui"` |
| `set_viewport(SurfaceId, Viewport)` | Yes | Logical viewport |
| `commit(&NodeStore, &ChangeSet) -> BackendApplyStats` | Yes | Zero-copy in-process |
| `drain_events(&mut EventBatchBuf)` | Default no-op | Layout/resize + plugin events |
| `layout_of(NodeId)` | Default `None` | Layout query |
| `reset()` | Yes | Reset state |

Cross-boundary (`cdylib` hot reload, `nv pair`) frames arrive as `NV02` and pass through `StoreWireReplica<B: StoreBackend>` (`store_backend.rs:54`, `submit_nv02_frame` :176). Any `StoreBackend` gets wire replay for free.

### 1.2 What `LaidOutScene` Provides

`HeadlessBackend<L>` (`packages/backends/headless/src/lib.rs:118`, 563 prod LOC) is a thin wrapper over `nativeview_layout::LaidOutScene<L>` (`packages/core/layout/src/scene/mod.rs:94`). `LaidOutScene` already owns:

- Commit pipeline (`scene/commit.rs:64` `commit_frame_with` + `CommitHooks`).
- Hit-testing (`scene/hit/`, `scene/interaction.rs:271`), `InteractionTracker`, `effective_visual`, `effective_cursor`, `set_focus_in_store` (`scene/interaction.rs:155-613`), and pointer/gesture resolution (`scene/pointer/`).
- Semantics (`SemanticTree::with_oracle(store, scene.style_cascade())`).
- Scroll offsets and scroll physics (`scene/scroll/mod.rs:308,453`, `scroll/chain.rs:403`).
- Overlays/top layer (`scene/overlay/`, `scene/light/mod.rs:100,148`), close-request routing (`scene/close_request.rs:31,50,100`), focus traversal (`scene/focus_traversal/mod.rs:400,496`), and focus recovery.
- Leaf hooks (`register_measure_hook`, `register_hit_test_hook`, `register_drag_contributor` at `scene/hooks.rs:15-99`) and text measurement injection (`set_text_measurer` at `scene/mod.rs:279`).

### 1.3 What `SkiaBackend` Adds on Top

| Piece | Location | Skia-bound? |
| :--- | :--- | :--- |
| Retained `CompositorScene` (property trees, local paint-op chunks, Appendix E replay) | `packages/core/compositor` (already Skia-free, wasm-clean) | No |
| Commit orchestration (frame-hook notify, scroll->hook, focus recovery, plugin epochs, `sync_commit`) | `skia/src/retained/trait_impl.rs:54-180`, `retained/bridge.rs:47-70` | No (only registry type) |
| Table registry dispatch masks, epochs, watchers, `prepare_batch`, `remove_node` | `skia/src/table_system/registry.rs:22-120` over `SlotRegistry` (`engine/src/ext/slot_registry.rs:103`) | Registry generic; `paint` takes `PluginCanvas` |
| Frame hooks (`SkiaFrameHook`, `SkiaFrameHooks`) | `skia/src/frame_hook.rs:33,148,356` | No (only `SkiaBackend` impl) |
| Scroll sync & animated-transform hit test | `skia/src/scroll.rs:56`, `scroll_physics.rs:94`, `hit_test.rs` | No (`paragraph_run_bounds` on `TextMeasurer`) |
| Text (`CosmicTextEngine`) & `SkiaEditHandler` | `skia/src/text/`, `text/edit_host.rs:115` | `CosmicTextEngine` yes; edit trait can be abstracted |
| Rasterization (`gpu/`, `retained/replay/skia.rs`) | `packages/backends/skia/src/` | Yes |

### 1.4 Direct Reuse & Seams to Factor

- **Reuse directly:** `LaidOutScene`, `CompositorScene`, and `replay_scene_into<S: ReplaySink>` (`compositor/src/replay/mod.rs:129`, `sink.rs:127`). `compositor/tests/skia_free_sink.rs` already validates a non-Skia 0-alloc `ReplaySink`. `LocalPaintOp` (`chunks/op.rs:43`) covers `FillRoundedRect`, `FillSnappedRect`, `StrokeRoundedRect`, `FillShape*`, `DrawShadow`, `PushLocalClip`, `DrawText`, `DrawParagraph`, and `Plugin`; focus rings arrive as compositor outline ops (`emit/mod.rs:575`).
- **Seams to factor (avoids `[INV:no-duplicate-functions]`):**
  1. Up-front: rename `SkiaFrameHook` -> `CompositorFrameHook` in `nativeview-compositor`; `motion/skia` (`motion/skia/src/lib.rs:11`, zero `skia_safe` use) then collapses into `motion` root behind a `compositor` feature.
  2. Once TUI runs live: minimal `CompositorTableSystem` supertrait + `RetainedTableRegistry<S>` over `SlotRegistry` (implementing `CompositorPlugins` once), keeping Skia GPU fields in Skia.

---

## 2. Driver (`skia-desktop` / `skia-shell`) & CLI Integration

- **`DesktopApp`** (`skia-desktop/src/lib.rs:362`): `render`, `dispatch_events`, `take_close_request`, `take_key_outcome`, `apply_hot_patch`, `reload`, `tick`/`tick_demand`, `poll_async_work`, `install_wake_callback`, host-service binding. Implementations: `HotAppSlot` (`app/hot_slot.rs:126`), `RuntimeAppDesktopBridge`/`ReactiveSkiaApp` (`app/adapters.rs:81,264`), paired remote.
- **Portable core primitives:** `VsyncPacer` (`TimerVsyncPacer`, `ManualVsyncPacer` at `engine/src/ext/vsync.rs:119,156,368`), `FrameTickHook` (`engine/src/ext/frame/mod.rs:186`), `EventBatchBuf`, `LaidOutScene::resolve_pointer`, `LaidOutScene::dispatch_routing_close_request` (`[INV:close-request-single-path]`), `top_layer_press` (`scene/light/mod.rs:148`).
- **Hot reload & CLI wiring:**
  - `HotReloadClient` (`skia-desktop/src/app/hot_reload_client.rs:40`) sends `client_kind` (used by dev hub settle/ack in `tools/cli/src/dev/{control.rs:310,settle.rs:112}`); parameterize `client_kind` (`"tui"`) and later move `HotReloadClient` to `nativeview-wire`.
  - `DevLaunchTarget` (`tools/cli/src/dev/launch.rs:26`), `HostShell` (`tools/cli/src/build/host_cache.rs:17,448`), and `dev/tty.rs:28` (must hand off raw stdin/logs so the TUI child owns the terminal).
- **Why `SurfaceRuntime` was rejected:** `nv_runtime::SurfaceRuntime` (`packages/core/runtime/src/surface.rs:80`) exposes only flat `NvSceneView`, not `&NodeStore` or `CompositorScene`, preventing `TuiTableSystem` leaves and compositor replay.

---

## 3. Text & Units

- **`TextMeasurer`** (`packages/core/layout/src/measure.rs:287`): requires `measure(text, &TextStyle<&str>, max_width) -> (w, h)`; defaults exist for `measure_metrics`, `caret_rect`, `hit_test_offset`, `measure_paragraph`, `hit_test_paragraph`, `paragraph_run_bounds`. Reusable paragraph helpers live in `packages/core/layout/src/paragraph/measure.rs`.
- **Cell measurer requirements:** Width = sum of grapheme display widths (`unicode-width` + `unicode-segmentation`) * `CELL_W`; wrap at `floor(max_width / CELL_W)` honoring `white_space`/`word_break`/`overflow_wrap`/`max_lines`; implement `caret_rect`, `hit_test_offset`, and paragraph methods. **Hard invariant:** the measurer and the cell painter must share one line-breaking iterator so layout and paint never diverge.
- **Units:** `Viewport { width, height, scale_factor }` (`engine/src/lib.rs:168`) uses isotropic logical points (`round_to_pixel_grid` in `layout/src/taffy_store/round.rs`). Decision #2 selects U1 (points with `cols * CELL_W` × `rows * CELL_H`, cumulative snapping in the painter, `PlatformLook::Terminal`, optional `@media (grid)`).

---

## 4. Module Leaves, Scaffold & Shared Policy

- **Registry & extension points:** Mirror `SkiaTableSystem` (`skia/src/table_system/mod.rs:38`). Register `TuiTableSystem` in `NAMED_EXTENSION_POINTS` (`tools/arch-invariants/src/hygiene/extension_points.rs:29`), landing with >= 2 consumer crates (`[INV:extension-point-has-consumers]`).
- **App selection:** Explicit registration in `hosts/tui-shell` and umbrella `packages/nativeview` (`tui` feature + `src/tui.rs` `register_standard_tui_systems`).
- **Scaffold (`packages/tools/scaffold`):** Add `Leaf::Tui` (`lib.rs:24`), `rust_leaf_vars` (`templates.rs:83`), template paint-stub variable (`templates/rust-leaf/lib.rs.tmpl`), `names.rs` reserved word, `expanded_leaf_dirs` (`workspace.rs:466`), and keep `[INV:module-scaffold-roundtrip]` green.
- **Shared policy & editing:**
  - Root `policy.rs` colors and value math are reusable across controls; sizes are pixel-oriented, so TUI registers cell-sized measure hooks/constants.
  - Keyboard control logic in `packages/framework/ui/src/components/**` is already renderer-neutral; leaves are paint-only. (Audit note: `time-picker/skia`, `color-picker/skia`, and `stepper/skia` contain dead test-only key helpers that should be cleaned up rather than cloned.)
  - Text-input edit state machine (`text-input/skia/src/edit/{key,ops,mod}.rs`, ~1.3k LOC) only touches `CosmicTextEngine` for `move_caret_visual` and `cursor_index_at_x_inner`; moving it to `text-input` root behind `editing` over `EditHandler` (in `nativeview-layout`) + `TextMeasurer::move_caret_visual` makes `text-input/tui` a thin painter + caret glyph.

---

## 5. Invariants & Placement Entries Needed

| Guard | Location | TUI Action |
| :--- | :--- | :--- |
| `[INV:backend-submodule-allowlist]` | `placement/backend_allowlist.rs:59` | Add `TUI` const + top-level `src/` rows (`Placement-Growth` trailer) |
| `[INV:backend-prod-loc-ratchet]` | `placement/loc_ratchet.rs:24` | Add `("packages/backends/tui", N)` (`Placement-Growth` trailer) |
| `[INV:host-prod-loc-ratchet]` | `placement/loc_ratchet.rs:40` | Add `("hosts/tui-shell", N)` (`Placement-Growth` trailer) |
| `APPROVED_HOST_CARGO_TOMLS` | `dag/mod.rs:46` | Register `hosts/tui-shell` (binary only) |
| `[INV:backend-no-capability-names]` | `placement/capability_names.rs` | Keep capability tokens out of `backends/tui` names |
| `[INV:shape-single-source-geometry]` | `native/box_shape.rs:108` | Call `emit_box_shape` or add reasoned exemption |
| `[INV:svg-native-every-host]` | `native/svg.rs:161,177` | Scoped via ADR-020; update `MODULE_BACKEND_DIRS` when `svg/tui` lands |
| `[INV:extension-point-has-consumers]` | `hygiene/extension_points.rs:29` | Add `TuiTableSystem` with >= 2 consumers |
| `[INV:progress-ssot-synced]` | `tools/progress-schema/src/lib.rs:42` | Add `"tui"` to `LEAF_ALLOWLIST`; L3 modules cannot list `stub` leaves (`validate.rs:365`) |
| `[INV:host-conformance-single-source]` | `tools/host-conformance/src/hosts.rs:5,54` | Add `Host::Tui` + runner (model: `skia-shell` conformance tests) |
| `.pi/land.json` & `scripts/check-all.sh` | `.pi/land.json:50`, `scripts/check-all.sh:328` | Add `tui` path rule + `--only tui` suite |

---

## 6. CPU Paths Available to `PixelPresenter` (No GPU)

| Module | Existing CPU Path | Location |
| :--- | :--- | :--- |
| `shader` | Zero-alloc `eval_preset_rgba(preset, u, v, t, uniforms) -> [u8; 4]` | `packages/modules/shader/src/cpu.rs:67` |
| `canvas` | `CanvasPainter`, `CanvasSink`, recorded `DrawList` / `CanvasOpRef` | `packages/modules/canvas/src/` |
| `svg` | Flat op stream `SvgPicture::from_words`, `items()`, `view_box_transform`, `path_parser`, `arc`, `gradient` | `packages/modules/svg/src/` |
| `image` | Pure-Rust `decode_png` / `decode_png_scaled`, `decode_image_uri`, `ImageCache` | `packages/modules/image/src/cache/` |
| `video` / `camera` / `gpu-canvas` | `with_decoded_cpu_frame` -> RGBA/BGRA (incl. YUV/P010/HDR tonemap) | `packages/core/resources/src/external_frame/cpu_decode.rs:288` |
| `charts` / `gauge` / `progress` | Renderer-neutral geometry/flat ops in roots | `packages/modules/{charts,gauge,progress}/src/` |
| `blur` | Backend effect (dim/no-op or box blur on RGBA regions) | `packages/modules/blur/` |

---

## 7. Overlays, Scroll, Motion, Focus Ring & Close Request

- **Overlays & backdrop:** `LaidOutScene` owns stacking plan and `top_layer_press` light dismiss; TUI implements `ReplaySink::paint_backdrop`.
- **Close request:** Route `Escape` via `nativeview_abi::CLOSE_KEY_ESCAPE` -> `LaidOutScene::dispatch_routing_close_request`.
- **Focus & focus ring:** Call `traverse_focus` on unconsumed `Tab`, record `FocusModality::Keyboard`, and render compositor outline ops (`emit/mod.rs:575`) as cell borders/inverse attributes.
- **Scroll:** Map SGR mouse wheel (buttons 64/65) and PageUp/Down/arrows to scroll deltas; paint thumbs via `ReplaySink::paint_scrollbar_thumb`; use cell-step scroll physics.
- **Motion & ticks:** Drive via shared `CompositorFrameHook` (after moving `motion/skia` to `motion` root behind `compositor`) and `FrameTickHook` on `TimerVsyncPacer`, honoring `set_reduce_animations`.
- **Semantics & IME:** Expose `SemanticTree` for tests/conformance; terminals deliver committed text (bracketed paste -> paste event, no preedit).
